"""Finds detection tools already on this computer, read-only and offline.

Nothing here installs, changes or deletes anything. Python environments are checked with
`importlib.util.find_spec` and package metadata only (no detector is imported), under the same
environment the detector workers run with, so "usable" means the worker would start. Ollama is
asked for its model list on 127.0.0.1 only; the network guard stays on.

The result is one entry per candidate tool:
    {layer, engine?, found, where, version, usable, reason, use}
`use` is the settings patch that makes the engine run that layer with the found install.
"""

import glob
import json
import os
import subprocess
import sys

HOME = os.path.expanduser("~")

# The packages each Python layer needs, and the distribution whose version is shown.
PY_LAYERS = {
    "regex": (["phonenumbers", "scrubadub"], "scrubadub"),
    "natasha": (["natasha"], "natasha"),
    "gliner": (["gliner", "google.protobuf"], "gliner"),
    "presidio": (["presidio_analyzer", "en_core_web_sm"], "presidio-analyzer"),
    "philter": (["philter_lite"], "philter-lite"),
    "opf": (["transformers", "torch"], "transformers"),
}
HF_MODELS = {"gliner": "urchade/gliner_multi_pii-v1", "opf": "openai/privacy-filter"}
MIN_PYTHON = (3, 9)

PROBE = r"""
import importlib.util, importlib.metadata, json, sys
mods, dists = json.loads(sys.argv[1])
def has(m):
    try:
        return importlib.util.find_spec(m) is not None
    except Exception:
        return False
def ver(d):
    try:
        return importlib.metadata.version(d)
    except Exception:
        return None
print(json.dumps({"python": list(sys.version_info[:3]), "mods": {m: has(m) for m in mods},
                  "versions": {d: ver(d) for d in dists}}))
"""


def _home(*parts):
    return os.path.join(HOME, *parts)


def hf_hub():
    return os.environ.get("HF_HUB_CACHE") or os.path.join(
        os.environ.get("HF_HOME") or _home(".cache", "huggingface"), "hub")


def hf_model_dir(repo):
    d = os.path.join(hf_hub(), "models--" + repo.replace("/", "--"))
    # A failed download can leave an empty directory or dangling snapshot links.
    for snapshot in glob.iglob(os.path.join(glob.escape(d), "snapshots", "*")):
        for path in glob.iglob(os.path.join(glob.escape(snapshot), "*")):
            if path.endswith((".safetensors", ".bin", ".pt", ".pth")):
                try:
                    if os.path.isfile(path) and os.path.getsize(path) > 0:
                        return d
                except OSError:
                    continue
    return None


# ------------------------------------------------------------------ Python environments

def _conda_roots():
    roots = [_home(n) for n in ("miniconda3", "anaconda3", "miniforge3", "mambaforge", "micromamba")]
    roots += ["/opt/miniconda3", "/opt/anaconda3", "/opt/homebrew/Caskroom/miniconda/base",
              "/opt/homebrew/Caskroom/miniforge/base", "/usr/local/miniconda3"]
    return [r for r in roots if os.path.isdir(r)]


def python_candidates(root=None, data=None):
    """Every Python interpreter worth checking, as (path, kind), deduplicated by real path."""
    data = data or os.path.join(HOME, ".confide")
    found = []
    for env in sorted(glob.glob(os.path.join(data, "envs", "*"))):
        found.append((os.path.join(env, "bin", "python"), "CONFIDE"))
    if root:
        for name in (".venv", "venv"):
            found.append((os.path.join(root, name, "bin", "python"), "project venv"))
    for base in _conda_roots():
        found.append((os.path.join(base, "bin", "python"), "conda"))
        for env in sorted(glob.glob(os.path.join(base, "envs", "*"))):
            found.append((os.path.join(env, "bin", "python"), "conda"))
    for env in sorted(glob.glob(_home(".pyenv", "versions", "*"))):
        found.append((os.path.join(env, "bin", "python"), "pyenv"))
    found += [("/opt/homebrew/bin/python3", "Homebrew"), ("/usr/local/bin/python3", "Homebrew")]
    # /usr/bin/python3 is a stub that offers to install developer tools when they are missing.
    if os.path.isdir("/Library/Developer/CommandLineTools") or os.path.isdir("/Applications/Xcode.app"):
        found.append(("/usr/bin/python3", "system"))
    found.append((sys.executable, "app"))
    seen, out = set(), []
    for path, kind in found:
        if not os.path.isfile(path) or not os.access(path, os.X_OK):
            continue
        # A venv shares its base interpreter's binary but has its own packages: key it by folder.
        env_dir = os.path.dirname(os.path.dirname(os.path.abspath(path)))
        is_venv = os.path.isfile(os.path.join(env_dir, "pyvenv.cfg"))
        real = env_dir if is_venv else os.path.realpath(path)
        if real in seen:
            continue
        seen.add(real)
        out.append((path, kind))
    return out


def probe_python(py, env, timeout=20):
    mods = sorted({m for need, _ in PY_LAYERS.values() for m in need})
    dists = sorted({d for _, d in PY_LAYERS.values()})
    try:
        r = subprocess.run([py, "-c", PROBE, json.dumps([mods, dists])], capture_output=True,
                           text=True, timeout=timeout, env=env)
        return json.loads(r.stdout.strip().splitlines()[-1]) if r.returncode == 0 else None
    except Exception:
        return None


def _rank(kind):
    return {"CONFIDE": 0, "app": 1, "project venv": 2, "conda": 3, "pyenv": 4}.get(kind, 5)


def scan_python(env, root=None, data=None):
    """One entry per Python layer: the best interpreter that has its packages."""
    probes = []
    for py, kind in python_candidates(root, data):
        info = probe_python(py, env)
        if info:
            probes.append((py, kind, info))
    out = []
    for layer, (need, dist) in PY_LAYERS.items():
        hits, partial = [], None
        for py, kind, info in probes:
            have = [m for m in need if info["mods"].get(m)]
            if len(have) == len(need):
                hits.append((py, kind, info))
            elif have and partial is None:
                partial = (py, [m for m in need if m not in have])
        entry = {"layer": layer, "found": bool(hits), "where": None, "version": None,
                 "usable": False, "reason": None, "use": None}
        if not hits:
            entry["reason"] = ("partly there, missing " + ", ".join(partial[1])) if partial else "not found"
            if partial:
                entry["where"] = partial[0]
            out.append(entry)
            continue
        hits.sort(key=lambda h: (tuple(h[2]["python"]) < MIN_PYTHON, _rank(h[1])))
        py, kind, info = hits[0]
        entry.update(where=py, version=info["versions"].get(dist), kind=kind)
        if tuple(info["python"]) < MIN_PYTHON:
            entry["reason"] = "Python %s is too old" % ".".join(map(str, info["python"]))
        elif layer in HF_MODELS and not hf_model_dir(HF_MODELS[layer]):
            entry["reason"] = "model %s not downloaded" % HF_MODELS[layer]
        else:
            entry["usable"] = True
            entry["use"] = {"layer_python": {layer: py}}
        out.append(entry)
    return out


# ------------------------------------------------------------------ language models

def _find_tool(name, extra=()):
    import shutil
    p = shutil.which(name)
    if p:
        return p
    for d in (_home(".confide", "bin"), "/opt/homebrew/bin", "/usr/local/bin", *extra):
        c = os.path.join(d, name)
        if os.path.exists(c):
            return c
    return None


def ollama_models(get_tags=None):
    """Model names from the local Ollama server, else from its manifests folder."""
    if get_tags:
        try:
            names = get_tags()
            if names is not None:
                return names
        except Exception:
            pass
    base = _home(".ollama", "models", "manifests", "registry.ollama.ai")
    names = []
    for path in sorted(glob.glob(os.path.join(base, "*", "*", "*"))):
        ns, model, tag = path.split(os.sep)[-3:]
        names.append((model if ns == "library" else ns + "/" + model) + ":" + tag)
    return names


def _ollama_tags():
    import urllib.request
    with urllib.request.urlopen("http://127.0.0.1:11434/api/tags", timeout=1.5) as r:
        return [m["name"] for m in json.load(r).get("models", [])]


def is_cloud_model(name):
    """Ollama's cloud models run on remote servers: text sent to them leaves the computer."""
    return "cloud" in name.lower().replace("_", "-").split(":")[-1] or name.lower().endswith("-cloud")


PREFERRED_OLLAMA = ("qwen2.5:3b", "qwen2.5:7b", "llama3.2:3b", "gemma2:2b")


def scan_ollama(get_tags=_ollama_tags):
    exe = _find_tool("ollama", ("/Applications/Ollama.app/Contents/Resources",))
    every = ollama_models(get_tags) if exe else []
    models = [m for m in every if not is_cloud_model(m)]
    entry = {"layer": "llm", "engine": "ollama", "found": bool(exe), "where": exe, "version": None,
             "usable": False, "reason": None, "use": None, "models": models}
    if not exe:
        entry["reason"] = "not found"
    elif not models:
        entry["reason"] = "only cloud models, which send text off this computer" if every else \
            "no models downloaded"
    else:
        pick = next((m for m in PREFERRED_OLLAMA if m in models), models[0])
        entry.update(usable=True, version=pick,
                     use={"llm_engine": "ollama", "ollama_model": pick})
    return entry


def gguf_files(data=None):
    data = data or os.path.join(HOME, ".confide")
    pats = [os.path.join(data, "models", "*.gguf"), _home(".cache", "llama.cpp", "*.gguf"),
            os.path.join(hf_hub(), "models--*", "snapshots", "*", "*.gguf"),
            os.path.join(hf_hub(), "models--*", "snapshots", "*", "*", "*.gguf")]
    out = []
    for pat in pats:
        for p in sorted(glob.glob(pat)):
            low = os.path.basename(p).lower()
            if "mmproj" in low or "embed" in low:
                continue
            out.append(p)
    return out


def scan_llamacpp(data=None):
    exe = _find_tool("llama-server")
    models = gguf_files(data)
    entry = {"layer": "llm", "engine": "llamacpp", "found": bool(exe or models), "where": exe,
             "version": None, "usable": False, "reason": None, "use": None, "models": models}
    if not exe:
        entry["reason"] = "llama-server not found" + (" (models found)" if models else "")
    elif not models:
        entry["reason"] = "no .gguf model found"
    else:
        # A small instruct model first: the default Qwen 2.5 3B, else the smallest file.
        pick = next((m for m in models if "qwen2.5-3b" in os.path.basename(m).lower()), None) \
            or min(models, key=lambda m: os.path.getsize(m) if os.path.exists(m) else 1 << 62)
        entry.update(usable=True, version=os.path.basename(pick),
                     use={"llm_engine": "llamacpp", "llm_model_path": pick})
    return entry


def scan_applefm():
    if sys.platform != "darwin":
        return None
    exe = _find_tool("fm")
    return {"layer": "llm", "engine": "applefm", "found": bool(exe), "where": exe, "version": None,
            "usable": bool(exe), "reason": None if exe else "not found",
            "use": {"llm_engine": "applefm"} if exe else None}


def scan_all(env, root=None, data=None, get_tags=_ollama_tags):
    items = scan_python(env, root, data)
    items += [scan_ollama(get_tags), scan_llamacpp(data)]
    fm = scan_applefm()
    if fm:
        items.append(fm)
    return items
