#!/usr/bin/env python3
"""CONFIDE engine: the local backend of the CONFIDE desktop app.

The app starts `engine.py serve` once and talks to it over stdin/stdout, one
JSON object per line. Every request carries an "id"; every reply echoes it.

PRIVACY
  - Text arrives on stdin and leaves only as span offsets, counts and the
    converted Markdown of a file the user chose. Nothing is written to disk and
    nothing is logged except error class names.
  - This process and every detector worker it starts load netguard/
    sitecustomize.py, which refuses any connection that is not to this computer.
  - Downloads (`install`) run in a separate process without the guard, and the
    app only sends `install` after the user approved it.

Requests (field "cmd"):
  hello                         -> engine version, platform, data dir
  status                        -> per-layer install state + available languages
  convert   {path}              -> {markdown, warnings} or {error}
  detect    {text, lang, mode, always_hide, never_hide}
            -> events {"event":"spans", "spans":[[start,end,TYPE,layer],...]} (cumulative,
               UTF-8 byte offsets, optional fifth field for a custom list replacement), then {"event":"done", lang, layers, skipped}
  benchmark {modes}             -> seconds per page for each mode, on a built-in sample
  install   {layer}             -> log lines, then done (needs network; app asks first)
  uninstall {layer}             -> deletes what the app installed for it, then done (offline)
  quit
Standard library only, Python >= 3.10.
"""
import json
import os
import platform
import re
import secrets
import shutil
import socket
import stat
import subprocess
import sys
import threading
import time
import urllib.request

# Never route loopback calls through a system proxy.
urllib.request.install_opener(urllib.request.build_opener(urllib.request.ProxyHandler({})))

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import components
from pathlib import Path
import convert as converter  # noqa: E402

VERSION = "0.1.0"
ROOT = os.environ.get("CONFIDE_ROOT") or os.path.dirname(os.path.dirname(HERE))
ANON = os.path.join(ROOT, "skills", "session-anonymizer", "scripts")
SRC = os.path.join(ROOT, "src")
GUARD = os.path.join(HERE, "netguard")
DATA = os.environ.get("CONFIDE_HOME") or os.path.join(os.path.expanduser("~"), ".confide")
ENVS = os.path.join(DATA, "envs")
CORE_DIRS = [os.path.join(ENVS, "core-%s-%d.%d" % (layer, *sys.version_info[:2]))
             for layer in ("regex", "natasha", "pdf")]
sys.path.extend(CORE_DIRS)

TYPES = {"PERSON", "LOCATION", "ADDRESS", "ORG", "PHONE", "EMAIL", "URL", "ID", "DATE",
         "MEDICATION", "AGE", "PROFESSION", "OTHER"}

# ------------------------------------------------------------------ layers

LAYERS = {
    "regex":    {"env": "core", "pip": ["scrubadub", "phonenumbers"], "imports": ["phonenumbers", "scrubadub"]},
    "natasha":  {"env": "core", "pip": ["natasha", "setuptools", "pymorphy2-dicts-ru"], "imports": ["natasha"]},
    "pdf":      {"env": "core", "pip": ["pypdf"], "imports": ["pypdf"]},
    "gliner":   {"env": "gliner", "pip": ["gliner==0.2.30", "transformers==5.22.2", "torch==2.9.1", "protobuf==7.37.1", "sentencepiece==0.2.3"], "imports": ["gliner", "google.protobuf"],
                 "hf": "urchade/gliner_multi_pii-v1"},
    "presidio": {"env": "presidio", "pip": ["presidio-analyzer>=2.2"], "imports": ["presidio_analyzer", "en_core_web_sm"]},
    "philter":  {"env": "philter", "pip": ["philter-lite==0.6.0", "nltk==3.10.4"], "imports": ["philter_lite"]},
    "opf":      {"env": "opf", "pip": ["transformers==5.27.1", "torch==2.9.1", "protobuf==7.37.1"],
                 "imports": ["transformers", "torch"], "hf": "openai/privacy-filter"},
    "llm":      {"env": None},
}

# Rough download sizes in MB, shown before an install. Estimates: wheels and models change size
# between releases, so the app says "about".
DOWNLOAD_MB = {"regex": 46, "natasha": 50, "pdf": 1, "gliner": 1280, "presidio": 40,
               "philter": 7, "opf": 2950, "llm": 2125}
OLLAMA_MODEL_MB = 2105

# Each text language is a preset: which layers each mode uses.
PRESETS = {
    "ru": {"name": "Russian", "fast": ["regex", "natasha"],
           "thorough": ["regex", "natasha", "gliner", "llm"],
           "maximum": ["regex", "natasha", "gliner", "llm"]},
    "en": {"name": "English", "fast": ["regex"],
           "thorough": ["regex", "gliner", "llm"],
           "maximum": ["regex", "presidio", "philter", "gliner", "opf", "llm"]},
    "uk": {"name": "Ukrainian", "fast": ["regex"], "thorough": ["regex", "gliner", "llm"],
           "maximum": ["regex", "gliner", "llm"]},
    "*":  {"name": "Other languages", "fast": ["regex"], "thorough": ["regex", "gliner", "llm"],
           "maximum": ["regex", "gliner", "llm"]},
}
for code, name in (("de", "German"), ("fr", "French"), ("es", "Spanish"), ("it", "Italian"),
                   ("pl", "Polish"), ("nl", "Dutch"), ("pt", "Portuguese")):
    PRESETS[code] = dict(PRESETS["*"], name=name)


def preset(lang):
    return PRESETS.get(lang, PRESETS["*"])


# ------------------------------------------------------------------ io

_out_lock = threading.Lock()


def send(obj):
    with _out_lock:
        sys.stdout.write(json.dumps(obj, ensure_ascii=False) + "\n")
        sys.stdout.flush()


def env_python(env):
    if env == "core":
        return sys.executable
    d = os.path.join(ENVS, env)
    for rel in ("bin/python", "Scripts/python.exe"):
        p = os.path.join(d, rel)
        if os.path.exists(p):
            return p
    return None


def python_for(layer, settings):
    """The interpreter for a layer: one the user chose from a scan, else CONFIDE's own."""
    chosen = (settings.get("layer_python") or {}).get(layer)
    if chosen and os.path.isfile(chosen):
        return chosen
    return env_python(LAYERS[layer]["env"])


def uses_found_python(layer, settings):
    return python_for(layer, settings) != env_python(LAYERS[layer]["env"])


def guarded_env(extra=None):
    keep = {"PATH", "HOME", "USER", "TMP", "TEMP", "TMPDIR", "LANG", "LC_ALL",
            "LC_CTYPE", "SYSTEMROOT", "WINDIR", "USERPROFILE", "APPDATA",
            "LOCALAPPDATA", "CONFIDE_HOME", "CONFIDE_GUARDED", "HF_HOME",
            "XDG_CACHE_HOME", "HUGGINGFACE_HUB_CACHE", "HF_HUB_CACHE"}
    env = {k: v for k, v in os.environ.items() if k.upper() in keep}
    env["PYTHONPATH"] = os.pathsep.join((GUARD, HERE, SRC, ANON))
    env["PYTHONIOENCODING"] = "utf-8"
    env["PYTHONNOUSERSITE"] = "1"
    env["PYTHONDONTWRITEBYTECODE"] = "1"
    env["PYTHONSAFEPATH"] = "1"
    # Local servers only: a system proxy would turn 127.0.0.1 into a remote hop.
    for k in list(env):
        if k.lower() in ("http_proxy", "https_proxy", "all_proxy"):
            del env[k]
    env["NO_PROXY"] = env["no_proxy"] = "127.0.0.1,localhost"
    env.update(extra or {})
    return env


# ------------------------------------------------------------------ language

_STOP = {
    "en": "the and you that was with have for not this but what are",
    "de": "und der die das ich nicht ist mit sie auch ein war",
    "fr": "le la les et je pas est que vous une des avec",
    "es": "el la que los las por una con para pero muy está",
    "it": "il che non per una sono della con anche come gli",
    "pl": "nie się jest że jak ale tak już mnie było jestem",
    "nl": "de het een niet dat van ik is je zijn maar ook",
    "pt": "que não uma com para os mas eu está muito você",
}
_STOP = {k: set(v.split()) for k, v in _STOP.items()}


# Ignore contact tokens for language scoring only. In particular ".com"
# must not count as Portuguese "com". Detectors retain the original offsets.
_CONTACT = re.compile(
    r"(?i)https?://\S+|www\.\S+|[\w.%+\-]+@[\w.\-]+|"
    r"(?:[\w\-]+\.)+[a-z]{2,63}\b(?:[/?#]\S*)?"
)


def detect_language(text):
    sample = " ".join(token for token in text[:20000].split()
                      if not _CONTACT.match(token.lstrip("(<[{'\"«“")))
    cyr = len(re.findall(r"[А-Яа-яЁёІіЇїЄєҐґ]", sample))
    lat = len(re.findall(r"[A-Za-zÀ-ÿĄ-ž]", sample))
    if cyr > lat:
        return "uk" if len(re.findall(r"[ІіЇїЄєҐґ]", sample)) > cyr * 0.01 else "ru"
    words = re.findall(r"[a-zà-ÿą-ž]+", sample.lower())
    best, score = "en", 0
    for code, stop in _STOP.items():
        s = sum(1 for w in words if w in stop)
        if s > score:
            best, score = code, s
    return best


# ------------------------------------------------------------------ in-process detectors

_ANON = None
_NATASHA = None


def anonymize_mod():
    global _ANON
    if _ANON is None:
        sys.path.insert(0, ANON)
        import anonymize
        _ANON = anonymize
    return _ANON


_EMAIL_SHAPE = re.compile(r"[A-Za-z0-9._%+\-]+@[A-Za-z0-9.\-]+\.[A-Za-z]{2,}")


def _names_from_addresses(text, addresses):
    """Propose a two-part name only when both words also form an email handle."""
    handles = set()
    for match in addresses:
        local = match.group().partition("@")[0].partition("+")[0]
        parts = re.fullmatch(r"([a-zA-Z]{2,})[._-]([a-zA-Z]{2,})", local)
        if parts:
            handles.add(tuple(word.lower() for word in parts.groups()))
    if handles:
        # A lookahead also considers "Mira Vale" in "Dear Mira Vale".
        pair = r"(?=(?<!\w)([A-Z][a-z]+)[ \t]+([A-Z][a-z]+)(?!\w))"
        for m in re.finditer(pair, text):
            if (m[1].lower(), m[2].lower()) in handles:
                yield m.start(1), m.end(2), "PERSON"


def run_regex(text):
    a = anonymize_mod()
    # Without its packages the pattern check still runs but misses phones and links.
    # Report it as missing: a partial check must never unlock Copy.
    if a.missing_packages(["regex"]):
        raise RuntimeError("not installed")
    # Label explicit case references before generic detectors. Equal-length
    # overlaps keep the first type. Never infer an ID from a bare product code.
    case_id = (r"(?i)\b(?:case(?:[ \t]+(?:id|no\.?|number))?|дело|номер[ \t]+дела)"
               r"[ \t]+(?:[№#][ \t]*)?([a-zа-яё]{1,6}-[0-9]{3,12})(?![\w-])")
    out = [(*m.span(1), "ID") for m in re.finditer(case_id, text)]
    for s in a.run_regex(text):
        # scrubadub also matches spoken/obfuscated mail ("me at marina.petrova"),
        # a false positive on normal prose. Replace its email layer with a strict
        # address scan so only real addresses are hidden.
        if s.label == "EMAIL":
            continue
        out.append((s.start, s.end, s.label))
    # Times next to scheduling prepositions are identifying details. Bare
    # numbers such as scores, ratios and section references are left alone.
    for match in re.finditer(r"(?i)\b(?:at|в|к|um|о|à|alle|a las)\s+((?:[01]?\d|2[0-3]):[0-5]\d(?::[0-5]\d)?(?:[ \t]*[ap]m)?)(?![\w:])", text):
        out.append((*match.span(1), "DATE"))
    addresses = list(_EMAIL_SHAPE.finditer(text))
    out += [(m.start(), m.end(), "EMAIL") for m in addresses]
    out.extend(_names_from_addresses(text, addresses))
    if hasattr(a, "find_ages"):
        out += [(s.start, s.end, "AGE") for s in a.find_ages(text)]
    return out


def run_natasha(text):
    global _NATASHA
    if _NATASHA is None:
        from natasha import Segmenter, NewsEmbedding, NewsNERTagger
        emb = NewsEmbedding()
        _NATASHA = (Segmenter(), NewsNERTagger(emb))
    from natasha import Doc
    seg, tagger = _NATASHA
    doc = Doc(text)
    doc.segment(seg)
    doc.tag_ner(tagger)
    m = {"PER": "PERSON", "LOC": "LOCATION", "ORG": "ORG"}
    out = [(s.start, s.stop, m.get(s.type, "OTHER")) for s in doc.spans]
    a = anonymize_mod()
    if hasattr(a, "find_patronymics"):
        out += [(s.start, s.end, "PERSON") for s in a.find_patronymics(text)]
    return out


def run_llm(text, llm):
    a = anonymize_mod()
    os.environ["LLM_API"] = llm["api"]
    os.environ["LLM_BASE_URL"] = llm["url"]
    # The shared transport prefers OPENAI_API_KEY. Never hand the user's own cloud key
    # to a local server; use the one-time key of the server this engine started.
    os.environ.pop("OPENAI_API_KEY", None)
    os.environ["LLM_API_KEY"] = llm.get("key") or ""
    if not http_ok(llm["health"]):
        raise RuntimeError("language model did not answer")
    errors = []
    spans = a.run_ollama_chunked(text, llm["model"], errors=errors)
    if errors:
        # A partial model result must not be reported as a successful review.
        raise RuntimeError("language model did not answer")
    return [(s.start, s.end, s.label) for s in spans]


# ------------------------------------------------------------------ worker detectors (other envs)

WORKER_CODE = r"""
import json, sys, io, contextlib, socket
if getattr(socket.socket.connect, "__name__", "") != "_guarded_connect":
    sys.exit(2)
layer = sys.argv[1]
real = sys.stdout; sys.stdout = sys.stderr
if layer in ("regex", "natasha"):
    import engine
    core = {"regex": engine.run_regex, "natasha": engine.run_natasha}[layer]
    fn = lambda text: [{"start": s, "end": e, "type": t} for s, e, t in core(text)]
else:
    from confide_eval.detectors import run_detectors as rd
    fn = {"gliner": rd.run_gliner, "presidio": rd.run_presidio,
          "philter": rd.run_philter, "opf": rd.run_opf_transformers}[layer]
real.write(json.dumps({"ready": True}) + "\n"); real.flush()
for line in sys.stdin:
    try:
        text = json.loads(line)["text"]
        with contextlib.redirect_stdout(io.StringIO()):
            spans = fn(text)
        out = {"spans": [[int(d["start"]), int(d["end"]), str(d["type"]).upper()] for d in spans]}
    except Exception as e:
        missing = isinstance(e, ImportError) or str(e) == "not installed"
        out = {"error": "not installed" if missing else type(e).__name__}
    real.write(json.dumps(out) + "\n"); real.flush()
"""


class Worker:
    def __init__(self, layer, py):
        if not py:
            raise RuntimeError("not installed")
        env = guarded_env({"HF_HUB_OFFLINE": "1", "TRANSFORMERS_OFFLINE": "1",
                           "HF_HUB_DISABLE_TELEMETRY": "1"})
        if layer in components.REPOS and py == env_python(layer):
            directory = Path(ENVS) / layer
            if not components.ready(directory, layer, verify=True):
                raise RuntimeError("not installed")
            components.environment(env, directory)
        self.p = subprocess.Popen([py, "-c", WORKER_CODE, layer], stdin=subprocess.PIPE,
                                  stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
                                  text=True, encoding="utf-8", env=env, bufsize=1)
        ready = self.p.stdout.readline()
        if not ready:
            raise RuntimeError("could not start")

    def run(self, text):
        self.p.stdin.write(json.dumps({"text": text}) + "\n")
        self.p.stdin.flush()
        line = self.p.stdout.readline()
        if not line:
            raise RuntimeError("stopped")
        r = json.loads(line)
        if "error" in r:
            raise RuntimeError(r["error"])
        return [tuple(s) for s in r["spans"]]

    def alive(self):
        return self.p.poll() is None


_WORKERS = {}


def worker(layer, settings=None):
    py = python_for(layer, settings or {})
    w = _WORKERS.get((layer, py))
    if w is None or not w.alive():
        w = Worker(layer, py)
        _WORKERS[(layer, py)] = w
    return w


# ------------------------------------------------------------------ LLM engine

def find_tool(name, extra=()):
    p = shutil.which(name)
    if p:
        return p
    for d in (os.path.join(DATA, "bin"), "/opt/homebrew/bin", "/usr/local/bin", *extra):
        c = os.path.join(d, name + (".exe" if os.name == "nt" else ""))
        if os.path.exists(c):
            return c
    return None


def http_ok(url, timeout=1.5):
    try:
        with urllib.request.urlopen(url, timeout=timeout) as r:
            return 200 <= r.status < 300
    except Exception:
        return False


# A model server must not outlive the app, even when the engine is killed outright. So it
# runs under a small supervisor that holds a pipe from the engine: when the engine closes
# the pipe or dies in any way, the read returns and the supervisor stops the server.
SUPERVISOR = r"""
import os, subprocess, sys, threading
server = subprocess.Popen(sys.argv[1:], stdin=subprocess.DEVNULL)
def stop_with_engine():
    while os.read(0, 64):
        pass
    server.terminate()
    try:
        server.wait(5)
    except subprocess.TimeoutExpired:
        server.kill()
threading.Thread(target=stop_with_engine, daemon=True).start()
code = server.wait()
os._exit(code if 0 <= code < 256 else 1)
"""

_SERVER = None  # {"for": what it serves, "proc": supervisor, "config": llm_config result}


def _stop_server():
    global _SERVER
    server, _SERVER = _SERVER, None
    if server:
        try:
            server["proc"].stdin.close()
            server["proc"].wait(10)
        except (OSError, subprocess.TimeoutExpired):
            pass


def _start_server(serves, cmd, env, config, seconds, *, defer=False):
    """Start our supervisor. Only defer readiness for a private Qwen scan."""
    global _SERVER
    _stop_server()
    proc = subprocess.Popen([sys.executable, "-c", SUPERVISOR, *cmd], stdin=subprocess.PIPE,
                            stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, env=env)
    _SERVER = {"for": serves, "proc": proc, "config": config}
    _SERVER["pending"] = seconds
    return None if defer else _await_server(_SERVER)


def _await_server(server):
    proc, config = server["proc"], server["config"]
    budget = server.get("pending")
    if budget is None:
        return config
    # Previous detectors may run for minutes. Give the LLM its full
    # readiness window once the first request actually needs it.
    deadline = time.monotonic() + budget
    while proc.poll() is None:
        # Both must hold: if our server could not take the port and exited, whatever
        # answers there is another program and must not receive any text.
        if http_ok(config["health"]) and proc.poll() is None:
            server.pop("pending", None)
            return config
        if time.monotonic() >= deadline:
            break
        time.sleep(0.1)
    _stop_server()
    raise RuntimeError("language model did not answer")


def _running_server(serves):
    """The config of the server this engine started for `serves`, if it still runs."""
    if _SERVER and _SERVER["for"] == serves and _SERVER["proc"].poll() is None:
        return _await_server(_SERVER)
    return None


def _free_port():
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


# Apache 2.0 Q4_K_M. Pin both the source revision and the downloaded bytes.
QWEN3 = {
    "1.7": ('Qwen3-1.7B-Q4_K_M.gguf', 'https://huggingface.co/unsloth/Qwen3-1.7B-GGUF/resolve/d7f544eead698dbd1f15126ef60b45a1e1933222/Qwen3-1.7B-Q4_K_M.gguf', 1107409472, 'b139949c5bd74937ad8ed8c8cf3d9ffb1e99c866c823204dc42c0d91fa181897'),
    "4": ('Qwen3-4B-Q4_K_M.gguf', 'https://huggingface.co/Qwen/Qwen3-4B-GGUF/resolve/bc640142c66e1fdd12af0bd68f40445458f3869b/Qwen3-4B-Q4_K_M.gguf', 2497280256, '7485fe6f11af29433bc51cab58009521f205840f5b4ae3a32fa7f92e8534fdf5'),
    "8": ('Qwen3-8B-Q4_K_M.gguf', 'https://huggingface.co/Qwen/Qwen3-8B-GGUF/resolve/7c41481f57cb95916b40956ab2f0b139b296d974/Qwen3-8B-Q4_K_M.gguf', 5027783488, 'd98cdcbd03e17ce47681435b5150e34c1417f50b5c0019dd560e4882c5745785'),
}


def q3(settings):
    if "qwen3" not in settings:
        return None  # legacy client, separate research license
    key = settings["qwen3"]
    if not isinstance(key, str) or key not in QWEN3:
        raise RuntimeError("Unknown Qwen3 size")
    return QWEN3[key]


OLLAMA_LOCAL_ONLY = "only local Ollama models are allowed"


def local_ollama_settings(settings, *, resolve_import=True):
    from urllib.parse import urlsplit
    from scan import is_cloud_model

    spec = q3(settings)
    tag = "qwen3:" + settings["qwen3"] + "b" if spec else "qwen2.5:3b"
    model = settings.get("ollama_model") or tag
    if not isinstance(model, str) or not model.strip() or is_cloud_model(model.strip()):
        raise RuntimeError(OLLAMA_LOCAL_ONLY)
    url = settings.get("ollama_url", "http://127.0.0.1:11434")
    try:
        parts = urlsplit(url)
        port = parts.port
    except (AttributeError, TypeError, ValueError):
        raise RuntimeError(OLLAMA_LOCAL_ONLY) from None
    if (parts.scheme != "http" or parts.hostname not in ("127.0.0.1", "::1", "localhost")
            or parts.username is not None or parts.password is not None
            or parts.path not in ("", "/") or parts.query or parts.fragment or port == 0):
        raise RuntimeError(OLLAMA_LOCAL_ONLY)
    model = model.strip()
    if resolve_import and model == tag and not (spec and settings.get("ollama_model")):
        receipt = Path(DATA) / "models" / (tag.replace(":", "-") + ".name" if spec else "ollama-qwen.name")
        # An explicit scan selection is independent of a managed download.
        # The empty default must never fall back to a mutable tag.
        if os.path.lexists(receipt) or not settings.get("ollama_model"):
            if url.rstrip("/") != "http://127.0.0.1:11434" or receipt.is_symlink() or not receipt.is_file():
                raise RuntimeError("not installed")
            try:
                imported = receipt.read_text()
            except (OSError, UnicodeError):
                raise RuntimeError("not installed") from None
            if not re.fullmatch((r"confide-qwen3:" if spec else r"confide-qwen25:") + r"[0-9a-f]{20}", imported):
                raise RuntimeError("not installed")
            model = imported
    return url.rstrip("/"), model


def require_local_ollama_model(url, model):
    # A downloaded cloud alias may look local by name. Check Ollama's inventory
    # without giving it any document text, and fail closed on unknown models.
    from scan import is_cloud_model

    try:
        with urllib.request.urlopen(url + "/api/tags", timeout=2) as response:
            inventory = json.load(response)["models"]
    except (OSError, KeyError, TypeError, ValueError):
        raise RuntimeError("language model did not answer") from None
    if not isinstance(inventory, list):
        raise RuntimeError("language model did not answer")
    def canonical(name):
        return name if ":" in name.rsplit("/", 1)[-1] else name + ":latest"

    matches = [
        entry for entry in inventory if isinstance(entry, dict)
        and any(isinstance(name, str) and canonical(name) == canonical(model)
                for name in (entry.get("name"), entry.get("model")))
    ]
    if not matches:
        raise RuntimeError("not installed")
    for entry in matches:
        names = [entry.get("name"), entry.get("model")]
        if (entry.get("remote_host") or entry.get("remote_model")
                or any(isinstance(name, str) and is_cloud_model(name) for name in names)
                or type(entry.get("size")) is not int or entry["size"] <= 0):
            raise RuntimeError(OLLAMA_LOCAL_ONLY)


def llm_config(settings, *, defer=False):
    """Start the chosen local engine if needed; return {api,url,health,model} or None.

    llama.cpp and Apple's model always run as this engine's own server on a private random
    port, never as whatever already answers on a known one. Ollama is a service the user
    runs, so its own address is used after checking that the model is local.
    """
    eng = settings.get("llm_engine", "llamacpp")
    if eng == "ollama":
        url, model = local_ollama_settings(settings)
        config = {"api": "ollama", "url": url, "health": url + "/api/tags", "model": model}
        if _SERVER and _SERVER["for"] != ("ollama", url):
            _stop_server()
        if not http_ok(config["health"]):
            exe = find_tool("ollama", ("/Applications/Ollama.app/Contents/Resources",))
            if not exe:
                return None
            _start_server(("ollama", url), [exe, "serve"],
                          guarded_env({"OLLAMA_HOST": url, "OLLAMA_NO_CLOUD": "1"}), config, 30)
        require_local_ollama_model(url, model)
        return config

    path = None if eng == "applefm" else llamacpp_model(settings)
    if path and not os.path.isfile(path):
        return None
    running = _running_server((eng, path))
    if running:
        return running
    port = str(_free_port())
    url = "http://127.0.0.1:" + port
    config = {"api": "openai", "url": url, "health": url + "/health"}
    env = guarded_env()
    if eng == "applefm":
        exe = find_tool("fm")
        if not exe:
            return None
        cmd, seconds = [exe, "serve", "--port", port], 60
        config["model"] = "system"
    else:
        # llama.cpp (default): a GGUF file downloaded by `install llm`
        managed = os.path.join(DATA, "bin", "llama-server")
        exe = managed if os.path.isfile(managed) else find_tool("llama-server")
        if not exe or not os.path.exists(path):
            return None
        cmd, seconds = [exe, "-m", path, "--host", "127.0.0.1", "--port", port, "-c", "8192"], 120
        if os.path.basename(path).lower().startswith("qwen3-"):
            cmd.extend(["-np", "1"])
            # Pinned b13672 supports this. An older local server may not
            # understand --reasoning and should still be able to launch.
            env.update(LLAMA_ARG_REASONING="off", LLAMA_ARG_CACHE_RAM="0",
                       LLAMA_ARG_UBATCH="128")
            if exe == managed:
                cmd.append("--no-warmup")
            config["model"] = os.path.basename(path).lower().split("-q4")[0]
        else:
            config["model"] = "qwen2.5-3b"
        # Other programs on this computer cannot use the server without this key. It goes
        # through the environment because arguments show up in process listings.
        config["key"] = env["LLAMA_API_KEY"] = secrets.token_urlsafe(32)
    return _start_server((eng, path), cmd, env, config, seconds, defer=defer)


def llm_ready(settings):
    eng = settings.get("llm_engine", "llamacpp")
    if eng == "ollama":
        try:
            url, model = local_ollama_settings(settings)
            require_local_ollama_model(url, model)
            return True
        except RuntimeError:
            return False
    if eng == "applefm":
        return bool(find_tool("fm"))
    return bool(find_tool("llama-server")) and os.path.exists(llamacpp_model(settings))


def llamacpp_model(settings):
    """A GGUF the user chose from a scan, else the one `install llm` downloads."""
    chosen = settings.get("llm_model_path")
    if chosen:
        return chosen
    spec = q3(settings)
    return os.path.join(DATA, "models", spec[0] if spec else "qwen2.5-3b-instruct-q4_k_m.gguf")


# ------------------------------------------------------------------ status

def hf_model_dir(repo):
    """Where huggingface_hub keeps a model repo: the shared cache, not CONFIDE_HOME."""
    hub = os.environ.get("HF_HUB_CACHE") or os.path.join(
        os.environ.get("HF_HOME") or os.path.join(os.path.expanduser("~"), ".cache", "huggingface"), "hub")
    return os.path.join(hub, "models--" + repo.replace("/", "--"))


def layer_ready(layer, settings):
    if layer == "llm":
        return llm_ready(settings)
    spec = LAYERS[layer]
    py = python_for(layer, settings)
    if not py:
        return False
    code = ("import importlib.util,sys;"
            "sys.exit(0 if all(importlib.util.find_spec(m) for m in sys.argv[1:]) else 1)")
    probe_env = guarded_env()
    if spec["env"] == "core" and py == sys.executable:
        probe_env["PYTHONPATH"] += os.pathsep + os.pathsep.join(CORE_DIRS)
    try:
        ok = subprocess.run([py, "-c", code, *spec["imports"]], timeout=60,
                            capture_output=True, env=probe_env).returncode == 0
    except Exception:
        return False
    if ok and layer in components.REPOS and py == env_python(layer):
        return components.ready(Path(ENVS) / layer, layer)
    if ok and spec.get("hf"):
        import scan
        ok = scan.hf_model_dir(spec["hf"]) is not None
    return ok


# ------------------------------------------------------------------ sizes and removal

MANIFEST = "installed.json"


def read_manifest():
    """What install.py downloaded outside CONFIDE_HOME, by layer: {layer: [path, ...]}."""
    try:
        with open(os.path.join(DATA, MANIFEST), encoding="utf-8") as f:
            data = json.load(f)
        return data if isinstance(data, dict) else {}
    except (OSError, ValueError):
        return {}


def write_manifest(data):
    path = os.path.join(DATA, MANIFEST)
    os.makedirs(DATA, exist_ok=True)
    with open(path + ".tmp", "w", encoding="utf-8") as f:
        json.dump(data, f, indent=1)
    os.replace(path + ".tmp", path)


def _inside(path, root):
    path, root = os.path.realpath(path), os.path.realpath(root)
    return path != root and os.path.commonpath([path, root]) == root


def owned_paths(layer, settings):
    """The files the app itself installed for a layer: what Remove deletes.

    Everything under CONFIDE_HOME is the app's own. A model in the shared Hugging Face cache
    counts only when install.py recorded downloading it, since other programs use that cache
    too. Core layers live in the app's own Python and are never removed; a layer running from
    an install the user picked in a scan is not the app's to remove either.
    """
    if layer == "llm":
        if settings.get("llm_engine", "llamacpp") != "llamacpp":
            return []
        paths = [os.path.join(DATA, "bin")]
        if not settings.get("llm_model_path"):
            paths.append(llamacpp_model(settings))
        return [p for p in paths if os.path.exists(p)]
    env = LAYERS[layer]["env"]
    if env in (None, "core") or uses_found_python(layer, settings):
        return []
    paths = [os.path.join(ENVS, env)]
    hub = os.path.dirname(hf_model_dir("x/x"))
    paths += [p for p in read_manifest().get(layer, []) if isinstance(p, str) and _inside(p, hub)]
    return [p for p in paths if os.path.exists(p)]


def disk_bytes(paths):
    """Bytes on disk under paths; each hard-linked file once, symlinks not followed."""
    seen, total = set(), 0
    for root in paths:
        walk = [(root, [], [""])] if os.path.isfile(root) else os.walk(root)
        for dirpath, _dirs, files in walk:
            for name in files:
                try:
                    st = os.lstat(os.path.join(dirpath, name) if name else dirpath)
                except OSError:
                    continue
                if not stat.S_ISREG(st.st_mode) or (st.st_dev, st.st_ino) in seen:
                    continue
                seen.add((st.st_dev, st.st_ino))
                total += st.st_size
    return total


def download_mb(layer, settings):
    if layer == "llm":
        eng = settings.get("llm_engine", "llamacpp")
        if eng != "applefm" and q3(settings):
            return (q3(settings)[2] + 999999) // 1000000
        return 0 if eng == "applefm" else OLLAMA_MODEL_MB if eng == "ollama" else DOWNLOAD_MB["llm"]
    return DOWNLOAD_MB.get(layer, 0)


def cmd_uninstall(req):
    """Deletes what the app installed for one layer. Offline; never touches found installs."""
    layer = req.get("layer")
    settings = req.get("settings") or {}
    if layer not in LAYERS:
        send({"id": req["id"], "event": "done", "removed": layer, "ok": False, "error": "unknown component"})
        return
    paths = owned_paths(layer, settings)
    freed = disk_bytes(paths)
    # Stop whatever runs from these files before deleting them.
    for key in [k for k in _WORKERS if k[0] == layer]:
        _WORKERS.pop(key).p.kill()
    if layer == "llm":
        _stop_server()
    ok = True
    for path in paths:
        try:
            if os.path.isdir(path) and not os.path.islink(path):
                shutil.rmtree(path)
            else:
                os.remove(path)
        except OSError:
            ok = False
    manifest = read_manifest()
    if layer in manifest:
        manifest[layer] = [p for p in manifest[layer] if os.path.exists(p)]
        if not manifest[layer]:
            del manifest[layer]
        write_manifest(manifest)
    send({"id": req["id"], "event": "done", "removed": layer, "ok": ok, "freed": freed})


def cmd_status(req):
    settings = req.get("settings") or {}
    layers = {name: layer_ready(name, settings) for name in LAYERS}
    tools = {}
    for name in LAYERS:
        owned = owned_paths(name, settings)
        tools[name] = {"download_mb": download_mb(name, settings),
                       "bytes": disk_bytes(owned) if owned else None,
                       "removable": bool(owned)}
    send({"id": req["id"], "layers": layers, "tools": tools,
          "presets": {k: {"name": v["name"], "fast": v["fast"], "thorough": v["thorough"],
                          "maximum": v["maximum"]} for k, v in PRESETS.items()}})


def _same_python(a, b):
    # Same folder and same binary: a venv and its base share the binary but not the folder.
    return bool(a and b) and os.path.dirname(os.path.abspath(a)) == os.path.dirname(os.path.abspath(b)) \
        and os.path.realpath(a) == os.path.realpath(b)


def in_use(item, settings):
    """Whether the engine already runs this layer with the found install."""
    use = item.get("use") or {}
    if item["layer"] != "llm":
        return _same_python(item.get("where"), python_for(item["layer"], settings))
    if use.get("llm_engine") != settings.get("llm_engine", "llamacpp"):
        return False
    if "ollama_model" in use:
        if settings.get("qwen3"):
            try:
                return use["ollama_model"] == local_ollama_settings(settings)[1]
            except RuntimeError:
                return False
        return use["ollama_model"] == settings.get("ollama_model", "qwen2.5:3b")
    if "llm_model_path" in use:
        return os.path.abspath(use["llm_model_path"]) == os.path.abspath(llamacpp_model(settings))
    return True


def cmd_scan(req):
    """Finds tools already on this computer. Read-only; see scan.py."""
    import scan
    settings = req.get("settings") or {}
    items = scan.scan_all(guarded_env(), ROOT, DATA)
    for item in items:
        if settings.get("qwen3") and item.get("usable") and item.get("layer") == "llm":
            if item.get("engine") == "llamacpp":
                name = q3(settings)[0]
                match = next((f for f in item["models"] if os.path.basename(f) == name), None)
                if match:
                    item.update(version=name, use={"llm_engine":"llamacpp","llm_model_path":match})
            elif item.get("engine") == "ollama":
                tag = "qwen3:" + settings["qwen3"] + "b"
                if tag in item["models"]:
                    item.update(version=tag, use={"llm_engine":"ollama","ollama_model":tag})
        item["in_use"] = bool(item["usable"] and in_use(item, settings))
    send({"id": req["id"], "scan": items})


# ------------------------------------------------------------------ detect

def _merge(spans):
    """Union of overlapping spans; type = the longest contributor's."""
    spans = sorted(spans, key=lambda s: (s[0], -(s[1] - s[0])))
    out = []
    for s, e, t, src in spans:
        if out and s < out[-1][1]:
            last = out[-1]
            if e - s > last[1] - last[0]:
                last[2] = t
            last[1] = max(last[1], e)
            if src not in last[3]:
                last[3] += "+" + src
        else:
            out.append([s, e, t, src])
    return out


def _user_list_spans(text, items, label_default="OTHER"):
    out = []
    for it in items:
        term = (it.get("text") or "").strip()
        if len(term) < 2:
            continue
        label = (it.get("label") or label_default).upper()
        for m in re.finditer(r"(?<!\w)" + re.escape(term) + r"(?!\w)", text, re.IGNORECASE):
            out.append((m.start(), m.end(), label if label in TYPES else "OTHER", "list"))
    return out


def _generic_activity(text, label):
    """Reject only entire generic activity or kinship terms mislabelled by the LLM."""
    value = " ".join(text.casefold().split())
    if label == "PROFESSION":
        return value in {"brother", "sister", "mother", "father", "son", "daughter", "sibling"}
    if label == "MEDICATION":
        return bool(re.fullmatch(
            r"(?:breathing|stretching|relaxation|grounding|mindfulness|meditation)"
            r" (?:exercises?|techniques?|practices?|routines?)", value))
    return False


def _propagate(text, spans):
    """Mask every other exact occurrence of a detected name, place or org."""
    seen = {}
    given = set()
    titles = {"Doctor", "Prof", "Herr", "Frau", "Mr", "Ms", "Professor", "Доктор", "Профессор", "Господин", "Госпожа", "Mrs", "Miss"}
    for s, e, t, source in spans:
        if t in ("PERSON", "LOCATION", "ORG", "ADDRESS"):
            word = text[s:e].strip()
            if len(word) >= 3:
                seen.setdefault(word, t)
            # A detector may only identify the full name on first mention.
            # Do not broaden a custom rule, a title, an initial or an acronym.
            parts = word.split()
            if (t == "PERSON" and source in {"natasha", "gliner", "llm"} and len(parts) in (2, 3)
                    and all(part.isalpha() and part.istitle() for part in parts)
                    and len(parts[0]) >= 3 and parts[0] not in titles):
                given.add(parts[0])
    extra = []
    for word, t in seen.items():
        for m in re.finditer(r"(?<!\w)" + re.escape(word) + r"(?!\w)", text):
            extra.append((m.start(), m.end(), t, "repeat"))
    for name in given.difference(seen):
        for m in re.finditer(r"(?<!\w)" + re.escape(name) + r"(?!\w)", text):
            following = re.match(r"[ \t]+([^\W\d_]+)", text[m.end():m.end()+80])
            if not following or not following[1].istitle():
                extra.append((m.start(), m.end(), "PERSON", "repeat"))
    return extra


def _overlaps(span, others):
    return any(span[0] < o[1] and o[0] < span[1] for o in others)


def _repeats(text, spans):
    """Repeat-step spans that cover something no other step found."""
    return [r for r in _propagate(text, spans) if not _overlaps(r, spans)]


def _counts(spans):
    """Types and counts only: never the words."""
    out = {}
    for sp in spans:
        t = sp[2] if sp[2] in TYPES else "OTHER"
        out[t] = out.get(t, 0) + 1
    return out


def _step(name, status, spans=(), earlier=(), seconds=None, reason=None):
    """One link of the chain: what a step found, and how much of it no earlier step had."""
    new = [sp for sp in spans if not _overlaps(sp, earlier)]
    step = {"step": name, "status": status, "found": _counts(spans), "new": len(new)}
    if seconds is not None:
        step["seconds"] = seconds
    if reason:
        step["reason"] = reason
    return step


def _to_bytes(text, spans):
    """Character offsets -> UTF-8 byte offsets (what the Rust app indexes by)."""
    marks = sorted({p for s in spans for p in (s[0], s[1])})
    table, pos, b = {}, 0, 0
    for m in marks:
        b += len(text[pos:m].encode("utf-8"))
        pos = m
        table[m] = b
    return [[table[s], table[e], t, src] for s, e, t, src in spans]


def _prepare_qwen(plan, settings):
    """Overlap model loading with earlier CPU detectors. No text is sent here."""
    if ("llm" not in plan[1:] or settings.get("llm_engine", "llamacpp") != "llamacpp"
            or settings.get("qwen3") not in ("1.7", "4", "8") or _SERVER is not None):
        return
    try:
        # Only the managed filenames and a local runtime. Limit concurrency
        # on small Macs and when users override the suggested RAM tier.
        size = settings["qwen3"]
        path = Path(llamacpp_model(settings))
        if (path.name != QWEN3[size][0] or path.is_symlink() or not path.is_file()
                or path.stat().st_size != QWEN3[size][2] or not (Path(DATA) / "bin/llama-server").is_file()):
            return
        values = subprocess.check_output(
            ["/usr/sbin/sysctl", "-n", "hw.memsize", "kern.memorystatus_vm_pressure_level"],
            timeout=1, stderr=subprocess.DEVNULL)
        ram, pressure = map(int, values.split())
        if pressure == 1 and ram >= (24 if size == "8" else 16) * 1024**3:
            llm_config(settings, defer=True)
    except (OSError, ValueError, RuntimeError, subprocess.SubprocessError):
        # The regular layer still runs and reports its own failure.
        return


def cmd_detect(req):
    rid = req["id"]
    text = req.get("text") or ""
    settings = req.get("settings") or {}
    lang = req.get("lang") or "auto"
    if lang == "auto":
        lang = detect_language(text)
    mode = req.get("mode") or "thorough"
    plan = list(preset(lang).get(mode, preset(lang)["thorough"]))
    never = {(it.get("text") or "").strip().lower() for it in req.get("never_hide") or []}
    send({"id": rid, "event": "start", "lang": lang, "lang_name": preset(lang)["name"], "layers": plan})

    def kept(spans):
        return [sp for sp in spans if text[sp[0]:sp[1]].strip().lower() not in never]

    always = req.get("always_hide") or []
    replacements = {it["text"].strip().casefold(): it["replacement"]
                    for it in always if it.get("text") and it.get("replacement")}
    found = kept(_user_list_spans(text, always))
    used, skipped, steps = [], {}, []
    if req.get("always_hide"):
        steps.append(_step("list", "ran", found))

    def publish():
        spans = kept(found)
        spans = spans + _repeats(text, spans)
        spans = [s for s in spans if text[s[0]:s[1]].strip().lower() not in never]
        merged = _merge([(s, e, t if t in TYPES else "OTHER", src) for s, e, t, src in spans])
        encoded = _to_bytes(text, merged)
        # Only attach a replacement to the complete list match. A merged,
        # wider range may contain other details that also need masking.
        if replacements:
            for (s, e, _, src), row in zip(merged, encoded):
                if "list" in src.split("+"):
                    replacement = replacements.get(text[s:e].casefold())
                    if replacement:
                        row.append(replacement)
        send({"id": rid, "event": "spans", "spans": encoded, "done_layers": list(used)})

    publish()
    for layer in plan:
        send({"id": rid, "event": "layer", "layer": layer})
        t0 = time.time()
        try:
            if LAYERS[layer].get("hf") and uses_found_python(layer, settings):
                import scan
                if not scan.hf_model_dir(LAYERS[layer]["hf"]):
                    raise RuntimeError("not installed")
            if layer in ("regex", "natasha") and uses_found_python(layer, settings):
                res = worker(layer, settings).run(text)
            elif layer == "regex":
                res = run_regex(text)
            elif layer == "natasha":
                res = run_natasha(text)
            elif layer == "llm":
                cfg = llm_config(settings)
                if not cfg:
                    raise RuntimeError("not installed")
                res = run_llm(text, cfg)
            else:
                detector = worker(layer, settings)
                if layer == "gliner":
                    # Let verification finish reading the model before competing
                    # for the same drive. GLiNER loads its libraries on first use.
                    _prepare_qwen(plan, settings)
                res = detector.run(text)
            classified = []
            for start, end, kind in res:
                if not 0 <= start < end <= len(text):
                    raise ValueError("Invalid detector range")
                label = str(kind).upper()
                if layer == "opf":
                    label = {"ACCOUNT_NUMBER": "ID", "SECRET": "OTHER"}.get(
                        label, label.removeprefix("PRIVATE_"))
                if layer == "llm" and _generic_activity(text[start:end], label):
                    continue
                classified.append((start, end, label, layer))
            mine = kept(classified)
            step = _step(layer, "ran", mine, found, round(time.time() - t0, 2))
            found.extend(mine)
            used.append(layer)
            publish()
        except ImportError:
            skipped[layer] = "not installed"
        except Exception as e:
            msg = str(e) if str(e) in ("not installed", "language model did not answer", OLLAMA_LOCAL_ONLY) else type(e).__name__
            skipped[layer] = msg
        if layer in skipped:
            status = "skipped" if skipped[layer] == "not installed" else "failed"
            step = _step(layer, status, seconds=round(time.time() - t0, 2), reason=skipped[layer])
        steps.append(step)
        send({"id": rid, "event": "layer_done", "layer": layer, "seconds": step["seconds"],
              "ok": layer in used, "found": step["found"], "new": step["new"]})
    base = kept(found)
    steps.append(_step("repeat", "ran", _repeats(text, base), base))
    send({"id": rid, "event": "done", "lang": lang, "layers": used, "skipped": skipped, "steps": steps})


# ------------------------------------------------------------------ convert / benchmark

def cmd_convert(req):
    try:
        md, warnings = converter.convert(req["path"])
        send({"id": req["id"], "markdown": md, "warnings": warnings})
    except converter.ConvertError as e:
        send({"id": req["id"], "error": str(e)})
    except Exception as e:
        send({"id": req["id"], "error": f"This file could not be read ({type(e).__name__})."})


SAMPLE = {
    "ru": ("Терапевт: Как прошла неделя после нашей встречи 21 ноября?\n"
           "Клиент: Тяжело. Сестра Марина приехала из Казани, на работе в клинике на Тверской был хаос. "
           "Мне 34, я всё ещё младшая медсестра. Доктор Петров просил перезвонить, +7 912 555-01-23.\n") * 4,
    "en": ("Therapist: How was the week since we met on 21 November?\n"
           "Client: Hard. My sister Marina came from Leeds, and work at St Mary's clinic was chaos. "
           "I'm 34 and still a junior nurse. Dr Peterson wants me to call him at 07700 900123.\n") * 4,
}
PAGE_CHARS = 2500


def cmd_benchmark(req):
    """Time each mode on a built-in sample (never the user's text). Returns s/page."""
    settings = req.get("settings") or {}
    lang = req.get("lang") or "ru"
    text = SAMPLE.get(lang, SAMPLE["en"])
    pages = len(text) / PAGE_CHARS
    result = {}
    cost = {}
    for mode in req.get("modes") or ["fast", "thorough", "maximum"]:
        total, missing = 0.0, []
        for layer in preset(lang)[mode]:
            if layer not in cost:
                t0 = time.time()
                try:
                    if layer == "regex":
                        run_regex(text)
                    elif layer == "natasha":
                        run_natasha(text)
                        t0 = time.time()
                        run_natasha(text)  # second run: model load is one-off
                    elif layer == "llm":
                        cfg = llm_config(settings)
                        if not cfg:
                            raise RuntimeError
                        run_llm(text, cfg)
                    else:
                        w = worker(layer, settings)
                        t0 = time.time()
                        w.run(text)
                    cost[layer] = time.time() - t0
                except Exception:
                    cost[layer] = None
            if cost[layer] is None:
                missing.append(layer)
            else:
                total += cost[layer]
        result[mode] = {"seconds_per_page": round(total / pages, 2), "missing": missing}
    mem = _memory_gb()
    send({"id": req["id"], "modes": result, "memory_gb": mem, "cpus": os.cpu_count(),
          "machine": platform.machine(), "system": platform.system()})


def _memory_gb():
    try:
        if sys.platform == "darwin":
            out = subprocess.run(["sysctl", "-n", "hw.memsize"], capture_output=True, text=True).stdout
            return round(int(out) / 2 ** 30, 1)
        if os.name == "nt":
            import ctypes

            class MS(ctypes.Structure):
                _fields_ = [("l", ctypes.c_ulong), ("m", ctypes.c_ulong), ("t", ctypes.c_ulonglong),
                            ("a", ctypes.c_ulonglong), ("tp", ctypes.c_ulonglong), ("ap", ctypes.c_ulonglong),
                            ("tv", ctypes.c_ulonglong), ("av", ctypes.c_ulonglong), ("x", ctypes.c_ulonglong)]
            ms = MS()
            ms.l = ctypes.sizeof(MS)
            ctypes.windll.kernel32.GlobalMemoryStatusEx(ctypes.byref(ms))
            return round(ms.t / 2 ** 30, 1)
        with open("/proc/meminfo") as f:
            return round(int(f.readline().split()[1]) / 2 ** 20, 1)
    except Exception:
        return None


# ------------------------------------------------------------------ install (network; user-approved)

INSTALL_CODE = os.path.join(HERE, "install.py")


def install_env():
    """The environment for install.py: no netguard, no forced-offline settings.

    The engine itself runs with netguard on PYTHONPATH and HF_HUB_OFFLINE=1 (set
    by sitecustomize). Inheriting either would block the downloads the user just
    approved, so strip the guard off PYTHONPATH and drop the offline switches.
    """
    env = dict(os.environ)
    paths = [p for p in env.get("PYTHONPATH", "").split(os.pathsep)
             if p and os.path.abspath(p) != os.path.abspath(GUARD)]
    if paths:
        env["PYTHONPATH"] = os.pathsep.join(paths)
    else:
        env.pop("PYTHONPATH", None)
    for key in ("HF_HUB_OFFLINE", "TRANSFORMERS_OFFLINE", "HF_DATASETS_OFFLINE"):
        env.pop(key, None)
    env["CONFIDE_GUARDED"] = "0"
    env["CONFIDE_HOME"] = DATA
    env["PYTHONIOENCODING"] = "utf-8"
    return env


def cmd_install(req):
    """Runs install.py WITHOUT the network guard, relaying its log lines."""
    p = subprocess.Popen([sys.executable, INSTALL_CODE, req["layer"], json.dumps(req.get("settings") or {})],
                         stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, encoding="utf-8",
                         env=install_env(), bufsize=1)
    for line in p.stdout:
        line = line.rstrip()
        if line:
            send({"id": req["id"], "event": "log", "line": line[-300:]})
    rc = p.wait()
    import importlib
    importlib.invalidate_caches()
    send({"id": req["id"], "event": "done", "ok": rc == 0})


# ------------------------------------------------------------------ main loop

def serve():
    send({"event": "ready", "version": VERSION})
    handlers = {"convert": cmd_convert, "detect": cmd_detect, "status": cmd_status,
                "benchmark": cmd_benchmark, "install": cmd_install, "scan": cmd_scan,
                "uninstall": cmd_uninstall}
    for line in sys.stdin:
        try:
            req = json.loads(line)
        except ValueError:
            continue
        cmd = req.get("cmd")
        if cmd == "quit":
            break
        if cmd == "hello":
            send({"id": req.get("id"), "version": VERSION, "python": platform.python_version(),
                  "system": platform.system(), "data": DATA})
            continue
        h = handlers.get(cmd)
        if not h:
            send({"id": req.get("id"), "error": "unknown command"})
            continue
        try:
            h(req)
        except Exception as e:
            send({"id": req.get("id"), "event": "done", "error": type(e).__name__})
        finally:
            # Release private model memory after the whole request, including failures.
            # Do not stop or unload models on a user-managed Ollama service.
            if (cmd in ("detect", "benchmark") and _SERVER and _SERVER["for"][0] == "llamacpp"
                    and _SERVER["config"]["model"].startswith("qwen3-")):
                _stop_server()
    for w in _WORKERS.values():
        w.p.kill()
    _stop_server()


def guard_active():
    import socket
    return getattr(socket.socket.connect, "__name__", "") == "_guarded_connect"


if __name__ == "__main__":
    if len(sys.argv) > 1 and sys.argv[1] == "serve":
        if not guard_active():
            if os.environ.get("CONFIDE_GUARDED") == "1":
                # Fail closed: never process text without the network guard.
                send({"event": "fatal", "error": "network guard could not be loaded"})
                sys.exit(3)
            os.execve(sys.executable, [sys.executable, os.path.abspath(__file__), "serve"],
                      guarded_env({"CONFIDE_GUARDED": "1"}))
        serve()
    else:
        print(__doc__)
