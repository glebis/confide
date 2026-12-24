#!/usr/bin/env python3
"""Install one CONFIDE layer.

Called by `engine.py cmd_install` as:

    python install.py <layer> <settings-json>

This is the ONLY process that runs without netguard: it downloads packages and
models. The engine starts it only after the user approved the install, and it
never receives the user's text — only a layer name and a small settings object.

Progress is printed as plain lines (the engine relays them to the app). Exit
code 0 means the layer is ready; anything else means it is not.

Layers (the source of truth for package lists is engine.LAYERS):
  regex, natasha, pdf   pip install into the app's own Python
  gliner, presidio, philter, opf
                        a private virtualenv under CONFIDE_HOME/envs/<env>,
                        then prefetch the model(s) that layer needs
  llm                   depends on settings["llm_engine"]:
                          llamacpp (default)  the llama.cpp server binary +
                                              Qwen2.5-3B-Instruct GGUF, both
                                              checksum-verified
                          ollama              import the verified GGUF locally
                          applefm             check Apple's `fm` tool is present
"""
import hashlib
import json
import os
import platform
import shutil
import subprocess
import sys
import tempfile
import urllib.request
import zipfile

HERE = os.path.dirname(os.path.abspath(__file__))
if HERE not in sys.path:
    sys.path.insert(0, HERE)

import components
from pathlib import Path
import engine  # noqa: E402  (LAYERS lives there)

# --- cloud endpoints (no user text ever goes near these) ----------------------
GITHUB_LATEST = "https://api.github.com/repos/ggml-org/llama.cpp/releases/latest"
QWEN_REVISION = "7dabda4d13d513e3e842b20f0d435c732f172cbe"
QWEN_SHA256 = "626b4a6678b86442240e33df819e00132d3ba7dddfe1cdc4fbb18e0a9615c62d"
HF_REPO = "Qwen/Qwen2.5-3B-Instruct-GGUF"
HF_FILE = "qwen2.5-3b-instruct-q4_k_m.gguf"
HF_TREE = "https://huggingface.co/api/models/{repo}/tree/main?recursive=1"
HF_RESOLVE = "https://huggingface.co/{repo}/resolve/7dabda4d13d513e3e842b20f0d435c732f172cbe/{path}?download=true"
USER_AGENT = "confide-install/0.1"


class InstallError(Exception):
    """A short, plain-language message for the app."""


# ------------------------------------------------------------------ locations

def data_dir():
    return os.environ.get("CONFIDE_HOME") or os.path.join(os.path.expanduser("~"), ".confide")


def envs_dir():
    return os.path.join(data_dir(), "envs")


def bin_dir():
    return os.path.join(data_dir(), "bin")


def models_dir():
    return os.path.join(data_dir(), "models")


def log(message):
    print(message, flush=True)


# ------------------------------------------------------------------ processes

def stream(cmd, env=None):
    """Run a command, echoing its output line by line; return the exit code."""
    p = subprocess.Popen(cmd, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                         text=True, encoding="utf-8", errors="replace", env=env)
    for line in p.stdout:
        line = line.rstrip()
        if line:
            log(line[:300])
    return p.wait()


def env_python(envdir):
    for rel in ("bin/python", "Scripts/python.exe"):
        candidate = os.path.join(envdir, rel)
        if os.path.exists(candidate):
            return candidate
    return None


def ensure_venv(envdir):
    """Create the private virtualenv if needed; return its Python path."""
    py = env_python(envdir)
    if py:
        log("Using the existing private environment.")
        return py
    os.makedirs(os.path.dirname(envdir), exist_ok=True)
    log("Creating a private environment...")
    rc = stream([sys.executable, "-m", "venv", envdir])
    if rc != 0:
        raise InstallError("This component could not be set up on this computer.")
    py = env_python(envdir)
    if not py:
        raise InstallError("This component could not be set up on this computer.")
    return py


def find_tool(name):
    """Find an executable on PATH or in CONFIDE_HOME/bin."""
    found = shutil.which(name)
    if found:
        return found
    ext = ".exe" if os.name == "nt" else ""
    candidate = os.path.join(bin_dir(), name + ext)
    return candidate if os.path.exists(candidate) else None


# ------------------------------------------------------------------ network

def open_url(url, timeout=120):
    request = urllib.request.Request(url, headers={"User-Agent": USER_AGENT})
    return urllib.request.urlopen(request, timeout=timeout)


def fetch_json(url):
    with open_url(url) as response:
        return json.loads(response.read().decode("utf-8"))


def download(url, dest):
    """Stream url to dest; the caller verifies checksums before trusting it."""
    with open_url(url) as response, open(dest, "wb") as f:
        shutil.copyfileobj(response, f, 1024 * 1024)


def sha256_file(path):
    digest = hashlib.sha256()
    with open(path, "rb") as f:
        for block in iter(lambda: f.read(1024 * 1024), b""):
            digest.update(block)
    return digest.hexdigest()


# ------------------------------------------------------------------ HF models

def hf_remote_sha(repo, filename):
    """The sha256 of an LFS file, as published by the Hugging Face API."""
    try:
        files = fetch_json(HF_TREE.format(repo=repo))
    except Exception as exc:
        raise InstallError("The model list could not be downloaded (%s)." % type(exc).__name__)
    for entry in files or []:
        if entry.get("path") == filename:
            lfs = entry.get("lfs") or {}
            return lfs.get("oid")
    return None


def model_folder(folder):
    if folder is None:
        os.makedirs(models_dir(), mode=0o700, exist_ok=True)
        return Path(models_dir())
    if not isinstance(folder, str) or not os.path.isabs(folder):
        raise InstallError("Select an existing model folder.")
    root = Path(folder)
    if not root.is_dir() or root.is_symlink() or not os.access(root, os.W_OK):
        raise InstallError("Reconnect the drive or select a writable model folder.")
    return root


def install_gguf(folder=None, spec=None):
    """Publish verified bytes without replacing existing files or recreating a missing volume."""
    try:
        _store_gguf(model_folder(folder), folder is None, spec)
    except FileExistsError as exc:
        raise InstallError("Another file appeared. Choose a different folder.") from exc
    except OSError as exc:
        raise InstallError("Check drive space, connection and write access.") from exc


def _store_gguf(root, internal, spec=None):
    filename, url, size, digest = spec or (HF_FILE, HF_RESOLVE.format(repo=HF_REPO, path=HF_FILE), 2104932768, QWEN_SHA256)
    dest = root / filename
    if not digest:
        raise InstallError("The model checksum could not be found.")
    if os.path.lexists(dest):
        if not dest.is_symlink() and dest.is_file() and sha256_file(dest) == digest:
            log("The language model is already installed.")
            return
        if spec or not internal or dest.is_symlink() or not dest.is_file():
            raise InstallError("Choose a different folder. A conflicting file exists.")
    if shutil.disk_usage(root).free < size + 64 * 1024**2:
        raise InstallError(f"The selected drive needs at least {(size+67000000)/1e9:.2f} GB free.")
    log(f"Downloading {filename}...")
    with tempfile.TemporaryDirectory(prefix=".confide-qwen-", dir=root, ignore_cleanup_errors=True) as work:
        if spec or not internal:
            # Check filesystem support before transferring the model.
            probe = Path(work) / "probe"
            probe.touch(exist_ok=False)
            os.link(probe, Path(work) / "probe-link")
        partial = Path(work) / "download.part"
        download(url, str(partial))
        if sha256_file(partial) != digest:
            raise InstallError("The downloaded model did not match its checksum. Please try again.")
        # Atomic, no clobber on APFS. A concurrent file always wins.
        if internal and not spec:
            os.replace(partial, dest)
        else:
            os.link(partial, dest)


# ------------------------------------------------------------------ llama.cpp

def asset_key(system, machine):
    """The release-asset tag for this OS/CPU, e.g. 'macos-arm64'."""
    system = (system or "").lower()
    machine = (machine or "").lower()
    if system == "darwin" or system == "macos":
        return "macos-arm64" if machine in ("arm64", "aarch64") else "macos-x64"
    if system.startswith("win"):
        return "win-arm64" if "arm" in machine else "win-x64"
    return "ubuntu-arm64" if machine in ("arm64", "aarch64") else "ubuntu-x64"


def pick_asset(assets, system, machine):
    """Choose the llama.cpp zip for this platform from a GitHub release."""
    key = asset_key(system, machine)
    for asset in assets or []:
        name = (asset.get("name") or "").lower()
        if key in name and name.endswith(".zip"):
            return asset
    return None


def _find_file(root, name):
    for dirpath, _dirs, files in os.walk(root):
        if name in files:
            return os.path.join(dirpath, name)
    return None


LLAMA_BUILD = "b13672"
LLAMA_DIGEST = "12d10f66f24bdf499e1debd83312d6fd920d5d0b6cedbcf37928215218fb4bae"


def install_mac_server():
    """Publish a verified, complete private directory only after all checks pass."""
    import tarfile
    from pathlib import Path
    dest = Path(bin_dir())
    dest.parent.mkdir(parents=True, exist_ok=True)
    name = f"llama-{LLAMA_BUILD}-bin-macos-arm64.tar.gz"
    url = f"https://github.com/ggml-org/llama.cpp/releases/download/{LLAMA_BUILD}/{name}"
    with tempfile.TemporaryDirectory(dir=dest.parent) as tmp:
        archive = Path(tmp) / name
        download(url, str(archive))
        if sha256_file(archive) != LLAMA_DIGEST:
            raise InstallError("The llama.cpp archive failed verification.")
        stage = Path(tmp) / "bin"
        stage.mkdir()
        with tarfile.open(archive, "r:gz") as tar:
            for member in tar:
                part = Path(member.name)
                if part.parent != Path("llama-" + LLAMA_BUILD):
                    continue
                if part.name != "llama-server" and part.suffix != ".dylib":
                    continue
                target = stage / part.name
                if member.isfile():
                    with tar.extractfile(member) as src, target.open("xb") as out:
                        shutil.copyfileobj(src, out)
                    target.chmod(0o755)
                elif member.issym() and Path(member.linkname).name == member.linkname and member.linkname.endswith(".dylib"):
                    target.symlink_to(member.linkname)
                else:
                    raise InstallError("Unexpected server archive entry.")
        if not (stage / "llama-server").is_file() or not all(f.is_file() for f in stage.iterdir()):
            raise InstallError("Incomplete llama.cpp archive.")
        if dest.exists():
            if dest.is_symlink() or any(dest.iterdir()):
                raise InstallError("Existing tools were left in place. Review them before reinstalling.")
        stage.rename(dest)


def install_llamacpp(system=None, machine=None, folder=None, spec=None):
    system = system or platform.system()
    machine = machine or platform.machine()
    exe_name = "llama-server" + (".exe" if os.name == "nt" else "")
    dest_dir = bin_dir()
    dest = os.path.join(dest_dir, exe_name)
    if system == "Darwin" and machine == "arm64":
        if not os.path.exists(dest):
            install_mac_server()
        install_gguf(folder, spec) if spec else (install_gguf() if folder is None else install_gguf(folder))
        return
    if not os.path.exists(dest):
        log("Downloading the llama.cpp engine...")
        try:
            release = fetch_json(GITHUB_LATEST)
        except Exception as exc:
            raise InstallError("The engine download list could not be read (%s)." % type(exc).__name__)
        asset = pick_asset(release.get("assets"), system, machine)
        if not asset:
            raise InstallError("The llama.cpp engine is not available for this computer.")
        work = tempfile.mkdtemp(prefix="confide-llama-")
        try:
            archive = os.path.join(work, "llama.zip")
            download(asset["browser_download_url"], archive)
            try:
                with zipfile.ZipFile(archive) as z:
                    z.extractall(work)
            except zipfile.BadZipFile:
                raise InstallError("The engine download was incomplete. Please try again.")
            found = _find_file(work, exe_name)
            if not found:
                raise InstallError("The engine download did not contain the server.")
            os.makedirs(dest_dir, exist_ok=True)
            source_dir = os.path.dirname(found)
            for name in os.listdir(source_dir):
                src = os.path.join(source_dir, name)
                dst = os.path.join(dest_dir, name)
                if os.path.isdir(src):
                    shutil.copytree(src, dst, dirs_exist_ok=True)
                else:
                    shutil.copy2(src, dst)
            if not os.path.exists(dest):
                raise InstallError("The engine could not be installed.")
            try:
                os.chmod(dest, 0o755)
            except OSError:
                pass
        finally:
            shutil.rmtree(work, ignore_errors=True)
    else:
        log("The llama.cpp engine is already installed.")
    install_gguf(folder, spec) if spec else (install_gguf() if folder is None else install_gguf(folder))


def record_download(layer, path):
    """Note a download made outside CONFIDE_HOME, so Remove may delete it later.

    Only what this installer fetched is recorded: a model that was already in the shared
    cache belongs to whoever put it there.
    """
    manifest_path = os.path.join(data_dir(), engine.MANIFEST)
    try:
        with open(manifest_path, encoding="utf-8") as f:
            manifest = json.load(f)
    except (OSError, ValueError):
        manifest = {}
    if not isinstance(manifest, dict):
        manifest = {}
    paths = manifest.setdefault(layer, [])
    if path not in paths:
        paths.append(path)
    os.makedirs(data_dir(), exist_ok=True)
    with open(manifest_path + ".tmp", "w", encoding="utf-8") as f:
        json.dump(manifest, f, indent=1)
    os.replace(manifest_path + ".tmp", manifest_path)


# ------------------------------------------------------------------ layers

def install_core(layer, spec):
    log("Installing the %s component..." % layer)
    root = envs_dir()
    os.makedirs(root, mode=0o700, exist_ok=True)
    target = os.path.join(root, "core-%s-%d.%d" % (layer, *sys.version_info[:2]))
    if os.path.lexists(target):
        raise InstallError("Component already exists. Review the existing installation.")
    with tempfile.TemporaryDirectory(dir=root) as work:
        stage = os.path.join(work, "packages")
        rc = stream([sys.executable, "-m", "pip", "install", "--target", stage,
                     "--disable-pip-version-check", "--no-compile", "--no-cache-dir",
                     "--isolated", "--index-url", "https://pypi.org/simple", "--only-binary=:all:",
                     "--require-hashes", "--no-deps", "-r", str(components.ROOT / (layer + ".txt"))])
        if rc == 0:
            components.prepare_core(layer, Path(stage), download, engine)
            os.rename(stage, target)
    if rc != 0:
        raise InstallError("The %s component could not be installed." % layer)


def install_env_layer(layer, spec):
    envdir = os.path.join(envs_dir(), spec["env"])
    root = Path(envdir)
    if root.is_symlink():
        raise InstallError("Refusing to replace a linked component.")
    if root.exists():
        py = env_python(envdir)
        try:
            if py and components.ready(root, layer, verify=True):
                components.probe(root, layer, py, engine)
                return
        except (OSError, ValueError, subprocess.SubprocessError):
            pass
        raise InstallError("Incomplete or damaged component. Remove it in Settings, then install again.")
    root.parent.mkdir(mode=0o700, parents=True, exist_ok=True)
    root.mkdir(mode=0o700)
    try:
        py = ensure_venv(envdir)
        log("Installing and verifying the %s component..." % layer)
        components.install(root, layer, py, stream, download, engine)
    except Exception as exc:
        # Only this call created this directory. Never modify a prior install.
        shutil.rmtree(root, ignore_errors=True)
        raise InstallError(f"{layer} failed installation or offline verification ({type(exc).__name__}).") from exc


OLLAMA_TAG = "qwen2.5:3b"


def require_qwen(settings, route):
    try:
        spec = engine.q3(settings)
    except RuntimeError as err:
        raise InstallError(str(err)) from err
    if spec:
        if settings.get("qwen_license") != f"{route}:apache-2.0:{spec[3]}":
            raise InstallError("Confirm the selected Qwen3 download.")
        return spec
    expected = f"{route}:{QWEN_REVISION}:{QWEN_SHA256}"
    if settings.get("qwen_license") != expected:
        raise InstallError("Accept the Qwen Research License before downloading this model.")


def install_ollama(settings):
    exe = find_tool("ollama")
    if not exe and sys.platform == "darwin":
        app = "/Applications/Ollama.app/Contents/Resources/ollama"
        exe = app if os.path.exists(app) else None
    if not exe:
        raise InstallError("Ollama is not installed. Install it from ollama.com, then try again.")
    try:
        endpoint, model = engine.local_ollama_settings(settings, resolve_import=False)
    except RuntimeError as err:
        raise InstallError("Only local Ollama models are allowed.") from err
    spec = require_qwen(settings, "ollama")
    if model != ("qwen3:" + settings["qwen3"] + "b" if spec else OLLAMA_TAG):
        raise InstallError("Only the approved Qwen model can be downloaded. Select other local models in Settings.")
    # Never pull a mutable tag. Import the exact licensed bytes into an
    # independent, uniquely named model on the local Ollama service.
    import secrets
    url = "http://127.0.0.1:11434"
    if endpoint != url:
        raise InstallError("Use the default local Ollama service for import.")
    if not engine.http_ok(url + "/api/tags"):
        raise InstallError("Start the local Ollama service before importing.")
    env = engine.guarded_env({"OLLAMA_HOST": url, "OLLAMA_NO_CLOUD": "1"})
    private_name = ("confide-qwen3:" if spec else "confide-qwen25:") + secrets.token_hex(10)
    models = Path(models_dir())
    models.mkdir(mode=0o700, parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=models) as work:
        filename, link, size, digest = spec or (HF_FILE, HF_RESOLVE.format(repo=HF_REPO, path=HF_FILE), 2104932768, QWEN_SHA256)
        if spec and shutil.disk_usage(models).free < size * 2 + 64 * 1024**2:
            raise InstallError("Insufficient space for local Ollama import.")
        source = Path(work) / filename
        components.fetch(link, source, size, digest, download)
        definition = Path(work) / "Modelfile"
        definition.write_text("FROM ./" + filename + "\n")
        if stream([exe, "create", private_name, "-f", str(definition)], env=env):
            raise InstallError("Local Ollama import failed.")
        inventory = fetch_json(url + "/api/tags").get("models", [])
        if not any(row.get("name") == private_name and not row.get("remote_host")
                   and not row.get("remote_model") for row in inventory):
            raise InstallError("Could not verify the local Ollama import.")
        receipt = Path(work) / "receipt"
        receipt.write_text(private_name)
        receipt.replace(models / (model.replace(":", "-") + ".name" if spec else "ollama-qwen.name"))


def install_applefm():
    if not find_tool("fm"):
        raise InstallError("Apple's language model tool (fm) was not found on this computer.")
    log("Apple's on-device language model is available.")


def install_llm(settings):
    route = settings.get("llm_engine") or "llamacpp"
    if route == "applefm":
        return install_applefm()
    if route not in ("llamacpp", "ollama"):
        raise InstallError("Unknown language model engine.")
    spec = require_qwen(settings, route)
    if route == "ollama":
        return install_ollama(settings)
    if "qwen_install_dir" in settings:
        folder = settings["qwen_install_dir"]
        if not folder:
            raise InstallError("Select an existing model folder.")
        model_folder(folder)
        return install_llamacpp(folder=folder, spec=spec) if spec else install_llamacpp(folder=folder)
    install_llamacpp(spec=spec) if spec else install_llamacpp()


def install_layer(layer, settings=None):
    settings = settings or {}
    if layer not in engine.LAYERS:
        raise InstallError("Unknown component.")
    spec = engine.LAYERS[layer]
    if layer == "llm":
        install_llm(settings)
        log("Done.")
        return
    if spec.get("env") == "core":
        install_core(layer, spec)
    else:
        install_env_layer(layer, spec)
    log("Done.")


# ------------------------------------------------------------------ entry point

def main(argv):
    if not argv:
        log("Usage: install.py <layer> <settings-json>")
        return 2
    layer = argv[0]
    settings = {}
    if len(argv) > 1:
        try:
            settings = json.loads(argv[1])
        except ValueError:
            settings = {}
    try:
        install_layer(layer, settings)
    except InstallError as exc:
        log("Error: %s" % exc)
        return 1
    except KeyboardInterrupt:
        return 130
    except Exception as exc:  # never echo arbitrary messages (may hold paths/URLs)
        log("Error: %s" % type(exc).__name__)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
