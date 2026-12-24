"""Locked optional components for the bundled macOS arm64 Python 3.11."""
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import zipfile

ROOT = Path(__file__).resolve().with_name("locked")
ASSETS = json.loads((ROOT / "assets.json").read_text())
REPOS = {
    "gliner": ("urchade/gliner_multi_pii-v1", "microsoft/mdeberta-v3-base"),
    "opf": ("openai/privacy-filter",),
    "philter": (),
    "presidio": (),
}
TAGGER = "averaged_perceptron_tagger_eng"
TAG_SHA = "6025f530624335c67d6547d44757b357b4e79bae030a0383e9887a92c1718f0b"


def fingerprint(layer):
    h = hashlib.sha256((ROOT / (layer + ".txt")).read_bytes())
    h.update(json.dumps([ASSETS[n] for n in REPOS[layer]], sort_keys=True).encode())
    h.update(TAG_SHA.encode())
    return h.hexdigest()


def environment(base, directory):
    base.update(HF_HUB_CACHE=str(directory / "hub"), HF_HOME=str(directory / "hf"),
                NLTK_DATA=str(directory / "nltk"), HF_HUB_OFFLINE="1",
                TRANSFORMERS_OFFLINE="1", HF_HUB_DISABLE_TELEMETRY="1")
    return base


def fetch(url, dest, size, sha, download):
    dest.parent.mkdir(parents=True, exist_ok=True)
    def valid(p):
        if p.is_symlink() or not p.is_file() or p.stat().st_size != size:
            return False
        h = hashlib.sha256()
        with p.open("rb") as f:
            for chunk in iter(lambda: f.read(1048576), b""):
                h.update(chunk)
        return h.hexdigest() == sha
    if valid(dest):
        return
    with tempfile.TemporaryDirectory(dir=dest.parent) as temp:
        partial = Path(temp) / "part"
        download(url, str(partial))
        if not valid(partial):
            raise ValueError("Component checksum or size mismatch")
        partial.replace(dest)


def repo_dir(directory, name):
    return directory / "hub" / ("models--" + name.replace("/", "--"))


def assets(directory, layer, download):
    for name in REPOS[layer]:
        spec = ASSETS[name]
        rev = spec["revision"]
        root = repo_dir(directory, name)
        for filename, (size, digest) in spec["files"].items():
            fetch(f"https://huggingface.co/{name}/resolve/{rev}/{filename}",
                  root / "snapshots" / rev / filename, size, digest, download)
        (root / "refs").mkdir(parents=True, exist_ok=True)
        (root / "refs/main").write_text(rev)
    if layer == "philter":
        path = directory / (TAGGER + ".zip")
        fetch(f"https://raw.githubusercontent.com/nltk/nltk_data/gh-pages/packages/taggers/{TAGGER}.zip",
              path, 1539115, TAG_SHA, download)
        target = directory / "nltk/taggers" / TAGGER
        target.mkdir(parents=True, exist_ok=True)
        with zipfile.ZipFile(path) as z:
            for suffix in ("classes", "tagdict", "weights"):
                name = f"{TAGGER}.{suffix}.json"
                (target / name).write_bytes(z.read(f"{TAGGER}/{name}"))


def valid_file(path, digest):
    if path.is_symlink() or not path.is_file():
        return False
    with path.open("rb") as file:
        return hashlib.file_digest(file, "sha256").hexdigest() == digest


def ready(directory, layer, *, verify=False):
    try:
        marker = directory / ".verified"
        if directory.is_symlink() or marker.is_symlink() or not marker.is_file():
            return False
        if marker.read_text() != fingerprint(layer):
            return False
        if layer == "philter":
            root = directory / "nltk/taggers" / TAGGER
            files = [root / f"{TAGGER}.{k}.json" for k in ("classes", "tagdict", "weights")]
            if not verify:
                return all(not path.is_symlink() and path.is_file() for path in files)
            archive = directory / (TAGGER + ".zip")
            if not valid_file(archive, TAG_SHA):
                return False
            with zipfile.ZipFile(archive) as z:
                return all(valid_file(path, hashlib.sha256(z.read(f"{TAGGER}/{path.name}")).hexdigest())
                           for path in files)
        for name in REPOS[layer]:
            root = repo_dir(directory, name)
            rev = ASSETS[name]["revision"]
            ref = root / "refs/main"
            if ref.is_symlink() or not ref.is_file() or ref.read_text() != rev:
                return False
            for file, (size, digest) in ASSETS[name]["files"].items():
                path = root / "snapshots" / rev / file
                if path.is_symlink() or not path.is_file():
                    return False
                if path.stat().st_size != size or (verify and not valid_file(path, digest)):
                    return False
        return True
    except (OSError, UnicodeError):
        return False


def install(directory, layer, py, stream, download, engine):
    marker = directory / ".verified"
    marker.unlink(missing_ok=True)
    lock = ROOT / (layer + ".txt")
    if stream([py, "-m", "pip", "install", "--disable-pip-version-check", "--no-cache-dir",
               "--isolated", "--index-url", "https://pypi.org/simple", "--only-binary=:all:",
               "--require-hashes", "--no-deps", "-r", str(lock)]):
        raise ValueError("Package installation failed")
    if stream([py, "-m", "pip", "check"]):
        raise ValueError("Broken dependency set")
    assets(directory, layer, download)
    for notice in ("NOTICES.md", layer + ".notices"):
        shutil.copyfile(ROOT / notice, directory / notice)
    probe(directory, layer, py, engine)
    marker.write_text(fingerprint(layer))


def probe(directory, layer, py, engine):
    # A package lookup alone cannot establish that the offline resources work.
    run = subprocess.run([py, "-c", engine.WORKER_CODE, layer],
                         env=environment(engine.guarded_env(), directory),
                         input='{"text":"Pat Example pat@example.invalid"}\n',
                         capture_output=True, text=True, timeout=240, check=True)
    rows = [json.loads(x) for x in run.stdout.splitlines()]
    if len(rows) != 2 or not rows[0].get("ready") or not isinstance(rows[1].get("spans"), list):
        raise ValueError("Offline smoke failed")


def prepare_core(layer, stage, download, engine):
    if layer == "natasha":
        # Upstream publishes no wheel. Copy only the module and license from
        # the pinned archive, never running setup.py or a build backend.
        import tarfile
        archive = stage.parent / "docopt.tar.gz"
        fetch("https://files.pythonhosted.org/packages/a2/55/8f8cab2afd404cf578136ef2cc5dfb50baa1761b68c9da1fb1e4eed343c9/docopt-0.6.2.tar.gz",
              archive, 25901, "49b3a825280bd66b3aa83585ef59c4a8c82f2c8a522dbe754a8bc8d08c85c491", download)
        with tarfile.open(archive) as tar:
            for name, output in (("docopt.py", "docopt.py"), ("LICENSE-MIT", "docopt-LICENSE-MIT")):
                (stage / output).write_bytes(tar.extractfile("docopt-0.6.2/" + name).read())
    for notice in ("NOTICES.md", layer + ".notices"):
        shutil.copyfile(ROOT / notice, stage / notice)
    env = engine.guarded_env()
    env["PYTHONPATH"] += os.pathsep + str(stage)
    code = """import engine,sys
if not engine.guard_active():sys.exit(2)
if sys.argv[1]=='regex':
    assert engine.run_regex('pat@example.invalid')
elif sys.argv[1]=='natasha':
    assert engine.run_natasha('Мария Иванова из Казани.')
else:
    from pypdf import PdfWriter
    assert PdfWriter().add_blank_page(width=10,height=10)
"""
    subprocess.run([os.sys.executable,"-c",code,layer],env=env,check=True,
                   timeout=120,capture_output=True)
