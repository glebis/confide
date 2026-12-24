"""Tests for install.py — the only process allowed to use the network.

Every test sets CONFIDE_HOME to a temp dir (via the confide_home fixture) and
mocks out any actual download or external process, so nothing here needs the
network and nothing touches the real ~/.confide.
"""
import os
import zipfile

import pytest

import install

direct_consent = f"llamacpp:{install.QWEN_REVISION}:{install.QWEN_SHA256}"
ollama_consent = f"ollama:{install.QWEN_REVISION}:{install.QWEN_SHA256}"


# ------------------------------------------------------------------ helpers

def test_asset_key_for_platforms():
    assert install.asset_key("Darwin", "arm64") == "macos-arm64"
    assert install.asset_key("Darwin", "x86_64") == "macos-x64"
    assert install.asset_key("Windows", "AMD64") == "win-x64"
    assert install.asset_key("Windows", "ARM64") == "win-arm64"
    assert install.asset_key("Linux", "x86_64") == "ubuntu-x64"
    assert install.asset_key("Linux", "aarch64") == "ubuntu-arm64"


def test_pick_asset_chooses_matching_zip():
    assets = [
        {"name": "llama-b100-macos-arm64.zip", "browser_download_url": "u1"},
        {"name": "llama-b100-ubuntu-x64.zip", "browser_download_url": "u2"},
        {"name": "llama-b100-macos-arm64.tar.gz", "browser_download_url": "u3"},
    ]
    chosen = install.pick_asset(assets, "Darwin", "arm64")
    assert chosen["browser_download_url"] == "u1"
    assert install.pick_asset(assets, "Linux", "x86_64")["browser_download_url"] == "u2"
    assert install.pick_asset(assets, "Windows", "x86_64") is None


def test_data_paths_follow_confide_home(confide_home):
    assert install.data_dir() == str(confide_home)
    assert install.envs_dir() == os.path.join(str(confide_home), "envs")
    assert install.bin_dir() == os.path.join(str(confide_home), "bin")
    assert install.models_dir() == os.path.join(str(confide_home), "models")


# ------------------------------------------------------------------ core layers

def test_core_layer_runs_pip(confide_home, monkeypatch):
    calls = []

    def fake_stream(cmd, env=None):
        calls.append(cmd)
        os.makedirs(cmd[cmd.index("--target") + 1])
        return 0

    monkeypatch.setattr(install, "stream", fake_stream)
    monkeypatch.setattr(install.components, "prepare_core", lambda *_: None)
    install.install_layer("regex", {})

    assert len(calls) == 1
    cmd = calls[0]
    assert cmd[1:4] == ["-m", "pip", "install"]
    assert cmd[4] == "--target" and cmd[5].startswith(str(confide_home))
    assert "--require-hashes" in cmd and cmd[-1].endswith("regex.txt")


def test_core_layer_failure_raises(confide_home, monkeypatch):
    monkeypatch.setattr(install, "stream", lambda cmd, env=None: 1)
    with pytest.raises(install.InstallError):
        install.install_layer("pdf", {})


def test_unknown_layer_raises():
    with pytest.raises(install.InstallError):
        install.install_layer("does-not-exist", {})


# ------------------------------------------------------------------ venv layers

def test_env_layer_creates_venv_and_installs(confide_home, monkeypatch):
    envdir = os.path.join(install.envs_dir(), "gliner")
    py = os.path.join(envdir, "bin", "python")
    created = {}

    def fake_ensure(d):
        created["dir"] = d
        os.makedirs(os.path.dirname(py), exist_ok=True)
        open(py, "w").close()
        return py

    pip_calls = []
    monkeypatch.setattr(install, "ensure_venv", fake_ensure)
    monkeypatch.setattr(install, "stream", lambda cmd, env=None: pip_calls.append(cmd) or 0)
    monkeypatch.setattr(install.components, "assets", lambda directory, layer, download: created.setdefault("hf", layer))
    monkeypatch.setattr(install.subprocess, "run", lambda *a,**kw: type("Reply",(),{"stdout":'{"ready":true}\n{"spans":[]}'})())

    install.install_layer("gliner", {})

    assert created["dir"] == envdir
    assert pip_calls[0][0] == py
    assert pip_calls[0][1:4] == ["-m", "pip", "install"]
    assert created["hf"] == "gliner"
    assert "--require-hashes" in pip_calls[0]


def test_presidio_locks_spacy_model_and_packages():
    lock = (install.components.ROOT / "presidio.txt").read_text()
    assert "en_core_web_sm-3.8.0-py3-none-any.whl --hash=sha256:1932429" in lock
    assert "presidio_analyzer==2.2.366" in lock or "presidio-analyzer==2.2.366" in lock


def test_legacy_install_is_preserved(confide_home):
    import pathlib
    target = pathlib.Path(install.envs_dir()) / "opf"
    target.mkdir(parents=True)
    (target / "sentinel").write_text("old")
    with pytest.raises(install.InstallError,match="Remove"):
        install.install_layer("opf")
    assert (target / "sentinel").read_text() == "old"


def test_ensure_venv_uses_existing(confide_home, monkeypatch):
    envdir = os.path.join(install.envs_dir(), "opf")
    py = os.path.join(envdir, "bin", "python")
    os.makedirs(os.path.dirname(py), exist_ok=True)
    open(py, "w").close()
    monkeypatch.setattr(install, "stream", lambda *a, **k: pytest.fail("should not create"))
    assert install.ensure_venv(envdir) == py


# ------------------------------------------------------------------ GGUF download

def test_gguf_verifies_checksum(confide_home, monkeypatch):
    payload = b"gguf-bytes"

    def fake_remote_sha(repo, filename):
        assert repo == install.HF_REPO and filename == install.HF_FILE
        import hashlib
        return hashlib.sha256(payload).hexdigest()

    def fake_download(url, dest):
        os.makedirs(os.path.dirname(dest), exist_ok=True)
        with open(dest, "wb") as f:
            f.write(payload)

    monkeypatch.setattr(install, "QWEN_SHA256", fake_remote_sha(install.HF_REPO, install.HF_FILE))
    monkeypatch.setattr(install, "download", fake_download)
    install.install_gguf()

    dest = os.path.join(install.models_dir(), install.HF_FILE)
    assert open(dest, "rb").read() == payload


def test_gguf_rejects_bad_checksum(confide_home, monkeypatch):
    def fake_download(url, dest):
        os.makedirs(os.path.dirname(dest), exist_ok=True)
        open(dest, "wb").write(b"corrupt")

    monkeypatch.setattr(install, "hf_remote_sha", lambda r, f: "deadbeef")
    monkeypatch.setattr(install, "download", fake_download)
    with pytest.raises(install.InstallError):
        install.install_gguf()
    # The partial file must not be left behind as if it were the model.
    assert not os.path.exists(os.path.join(install.models_dir(), install.HF_FILE))


def test_gguf_skips_when_already_present(confide_home, monkeypatch):
    import hashlib
    payload = b"already-here"
    dest = os.path.join(install.models_dir(), install.HF_FILE)
    os.makedirs(os.path.dirname(dest), exist_ok=True)
    open(dest, "wb").write(payload)
    monkeypatch.setattr(install, "QWEN_SHA256", hashlib.sha256(payload).hexdigest())
    monkeypatch.setattr(install, "download", lambda *a, **k: pytest.fail("should skip download"))
    install.install_gguf()


def test_hf_remote_sha_reads_lfs_oid(confide_home, monkeypatch):
    tree = [{"path": "other.bin"}, {"path": install.HF_FILE, "lfs": {"oid": "abc123"}}]
    monkeypatch.setattr(install, "fetch_json", lambda url: tree)
    assert install.hf_remote_sha(install.HF_REPO, install.HF_FILE) == "abc123"
    assert install.hf_remote_sha(install.HF_REPO, "missing.bin") is None


# ------------------------------------------------------------------ llama.cpp

def _make_release_zip(tmp_path):
    """A fake llama.cpp release zip with the server binary inside."""
    src = tmp_path / "build" / "bin"
    src.mkdir(parents=True)
    exe = src / "llama-server"
    exe.write_bytes(b"#!/bin/sh\n")
    archive = tmp_path / "llama.zip"
    with zipfile.ZipFile(archive, "w") as z:
        z.write(exe, "build/bin/llama-server")
        (src / "libggml.dylib").write_bytes(b"lib")
        z.write(src / "libggml.dylib", "build/bin/libggml.dylib")
    return archive


def test_install_llamacpp_extracts_binary(confide_home, tmp_path, monkeypatch):
    archive = _make_release_zip(tmp_path)
    release = {"assets": [{"name": "llama-b1-ubuntu-x64.zip",
                           "browser_download_url": "https://example/llama.zip"}]}
    def fake_download(url, dest):
        os.makedirs(os.path.dirname(dest), exist_ok=True)
        with open(dest, "wb") as f:
            f.write(open(archive, "rb").read())

    monkeypatch.setattr(install, "fetch_json", lambda url: release)
    monkeypatch.setattr(install, "download", fake_download)
    monkeypatch.setattr(install, "install_gguf", lambda: None)

    install.install_llamacpp(system="Linux", machine="x86_64")

    dest = os.path.join(install.bin_dir(), "llama-server")
    assert os.path.exists(dest)
    assert os.path.exists(os.path.join(install.bin_dir(), "libggml.dylib"))
    assert os.access(dest, os.X_OK)


def test_install_llamacpp_missing_asset(confide_home, monkeypatch):
    monkeypatch.setattr(install, "fetch_json", lambda url: {"assets": []})
    with pytest.raises(install.InstallError):
        install.install_llamacpp(system="Windows", machine="x86_64")


def test_install_llamacpp_skips_when_present(confide_home, monkeypatch):
    dest = os.path.join(install.bin_dir(), "llama-server")
    os.makedirs(os.path.dirname(dest), exist_ok=True)
    open(dest, "wb").close()
    monkeypatch.setattr(install, "fetch_json", lambda url: pytest.fail("should not fetch"))
    monkeypatch.setattr(install, "install_gguf", lambda: None)
    install.install_llamacpp(system="Darwin", machine="arm64")


# ------------------------------------------------------------------ llm engines

def test_llm_llamacpp_default(confide_home, monkeypatch):
    called = {}
    monkeypatch.setattr(install, "install_llamacpp", lambda: called.setdefault("ok", True))
    install.install_layer("llm", {"qwen_license": direct_consent})
    assert called.get("ok")


def test_llm_ollama_verified_local_import(confide_home, monkeypatch):
    calls = []
    monkeypatch.setattr(install.engine,"DATA",str(confide_home))
    monkeypatch.setattr(install.engine,"http_ok",lambda _:True)
    def fake_download(url,dest,size,digest,download):
        assert install.QWEN_REVISION in url and digest==install.QWEN_SHA256
        dest.write_bytes(b"fixture")
    monkeypatch.setattr(install.components,"fetch",fake_download)
    monkeypatch.setattr(install,"fetch_json",lambda url:{"models":[{"name":calls[-1][2]}]})
    monkeypatch.setattr(install,"find_tool",lambda name:"/fake/ollama")
    monkeypatch.setattr(install,"stream",lambda cmd,env=None:calls.append(cmd) or 0)
    cfg=dict(llm_engine="ollama",ollama_model="qwen2.5:3b",qwen_license=ollama_consent)
    install.install_layer("llm",cfg)
    assert calls[0][1]=="create" and calls[0][2].startswith("confide-qwen25:")
    assert install.engine.local_ollama_settings(cfg)[1]==calls[0][2]
    install.install_layer("llm",cfg)
    assert calls[1][2] != calls[0][2]
    assert install.engine.local_ollama_settings(cfg)[1]==calls[1][2]


def test_llm_ollama_missing_raises(confide_home, monkeypatch):
    monkeypatch.setattr(install, "find_tool", lambda name: None)
    monkeypatch.setattr(install.os.path, "exists", lambda p: False)
    with pytest.raises(install.InstallError):
        install.install_layer("llm", {"llm_engine": "ollama", "qwen_license": ollama_consent})


def test_llm_applefm_present(confide_home, monkeypatch):
    monkeypatch.setattr(install, "find_tool", lambda name: "/usr/bin/fm")
    install.install_layer("llm", {"llm_engine": "applefm"})  # no raise


def test_llm_applefm_missing(confide_home, monkeypatch):
    monkeypatch.setattr(install, "find_tool", lambda name: None)
    with pytest.raises(install.InstallError):
        install.install_layer("llm", {"llm_engine": "applefm"})


# ------------------------------------------------------------------ entry point

def test_main_success(confide_home, monkeypatch):
    monkeypatch.setattr(install, "install_layer", lambda layer, settings: None)
    assert install.main(["regex", "{}"]) == 0


def test_main_install_error(confide_home, monkeypatch):
    def boom(layer, settings):
        raise install.InstallError("nope")
    monkeypatch.setattr(install, "install_layer", boom)
    assert install.main(["regex", "{}"]) == 1


def test_main_usage_without_args():
    assert install.main([]) == 2


def test_main_bad_settings_json(confide_home, monkeypatch):
    seen = {}
    monkeypatch.setattr(install, "install_layer", lambda layer, s: seen.update(s=s))
    assert install.main(["regex", "not json"]) == 0
    assert seen["s"] == {}


@pytest.mark.parametrize("route", ["llamacpp", "ollama"])
@pytest.mark.parametrize("revision", [None, "obsolete"])
def test_qwen_requires_current_license_before_network(route, revision, monkeypatch):
    monkeypatch.setattr(install, "install_llamacpp", lambda: pytest.fail("download"))
    monkeypatch.setattr(install, "install_ollama", lambda _: pytest.fail("pull"))
    with pytest.raises(install.InstallError, match="Qwen Research License"):
        install.install_layer("llm", {"llm_engine": route, "qwen_license": revision})


def test_mac_server_rejects_bad_archive_before_extract(confide_home, monkeypatch):
    from pathlib import Path
    monkeypatch.setattr(install, "download", lambda url, dest: Path(dest).write_bytes(b"corrupt"))
    with pytest.raises(install.InstallError, match="failed verification"):
        install.install_mac_server()
    assert not Path(install.bin_dir()).exists()


@pytest.mark.parametrize("name", ["hf.co/Qwen/Qwen2.5-3B-Instruct-GGUF", "QWEN2.5:3B", "qwen2.5:3b-alt", "other", "library/qwen2.5:3b"])
@pytest.mark.parametrize("token", [None, direct_consent, ollama_consent])
def test_alias_never_pulled(name, token, monkeypatch):
    monkeypatch.setattr(install, "find_tool", lambda _: "/fake/ollama")
    monkeypatch.setattr(install.engine, "http_ok", lambda _: pytest.fail("network"))
    monkeypatch.setattr(install, "stream", lambda *a, **k: pytest.fail("pull"))
    with pytest.raises(install.InstallError):
        install.install_layer("llm", dict(llm_engine="ollama", ollama_model=name, qwen_license=token))


@pytest.mark.parametrize("route,token", [("ollama",direct_consent),("llamacpp",ollama_consent),("bogus",direct_consent)])
def test_no_consent_replay(route,token,monkeypatch):
    monkeypatch.setattr(install,"install_llamacpp",lambda:pytest.fail("download"))
    monkeypatch.setattr(install,"install_ollama",lambda _:pytest.fail("pull"))
    with pytest.raises(install.InstallError):
        install.install_layer("llm",dict(llm_engine=route,qwen_license=token))


def test_external_gguf(confide_home, tmp_path, monkeypatch):
    import hashlib
    import engine
    folder = tmp_path / "Данные Mini"
    payload = b"synthetic-dummy-no-model"
    monkeypatch.setattr(install, "QWEN_SHA256", hashlib.sha256(payload).hexdigest())
    calls = []
    def fake_download(url, dest):
        calls.append(url)
        with open(dest, "wb") as stream:
            stream.write(payload)
    monkeypatch.setattr(install, "download", fake_download)
    with pytest.raises(install.InstallError):
        install.install_gguf(str(folder))
    assert not calls and not folder.exists()
    folder.mkdir()
    dest = folder / install.HF_FILE
    dest.write_bytes(b"keep")
    with pytest.raises(install.InstallError):
        install.install_gguf(str(folder))
    assert not calls and dest.read_bytes() == b"keep"
    dest.unlink()
    install.install_gguf(str(folder))
    install.install_gguf(str(folder))
    assert len(calls) == 1 and dest.read_bytes() == payload
    cfg = dict(llm_engine="llamacpp", llm_model_path=str(dest))
    assert str(dest) not in engine.owned_paths("llm", cfg)
    folder.rename(tmp_path / "detached")
    assert engine.llamacpp_model(cfg) == str(dest) and not dest.exists()


def test_external_drive_preflight_and_race(confide_home, tmp_path, monkeypatch):
    import hashlib
    folder = tmp_path / "model"
    folder.mkdir()
    dest = folder / install.HF_FILE
    monkeypatch.setattr(install, "QWEN_SHA256", hashlib.sha256(b"dummy").hexdigest())
    def denied(*args):
        raise OSError("no hard links")
    with monkeypatch.context() as m:
        m.setattr(install.os, "link", denied)
        m.setattr(install, "download", lambda *_: pytest.fail("unexpected download"))
        with pytest.raises(install.InstallError):
            install.install_gguf(str(folder))
    def race(url, target):
        dest.write_bytes(b"keep")
        with open(target,"wb") as stream:
            stream.write(b"dummy")
    monkeypatch.setattr(install, "download", race)
    with pytest.raises(install.InstallError):
        install.install_gguf(str(folder))
    assert dest.read_bytes() == b"keep"
    assert list(folder.iterdir()) == [dest]


@pytest.mark.parametrize("key", ["1.7", "4", "8"])
def test_qwen3_install_selection(confide_home, monkeypatch, key):
    from pathlib import Path
    import hashlib
    eng = install.engine
    monkeypatch.setattr(eng, "DATA", str(confide_home))
    filename, url, size, digest = eng.QWEN3[key]
    assert filename == f"Qwen3-{key}B-Q4_K_M.gguf"
    assert digest in (Path(__file__).parents[2] / "desktop/src/settings.rs").read_text()
    assert "/resolve/main/" not in url and url.endswith("/" + filename)
    cfg = {"qwen3":key, "llm_engine":"llamacpp"}
    assert eng.llamacpp_model(cfg).endswith(filename)
    assert eng.download_mb("llm",cfg) == (size+999999)//1000000
    assert eng.llamacpp_model(dict(cfg,llm_model_path="/manual.gguf")) == "/manual.gguf"
    for bad in ["", direct_consent, "ollama:apache-2.0:"+digest,"llamacpp:apache-2.0:bad"]:
        with pytest.raises(install.InstallError):
            install.install_llm(dict(cfg,qwen_license=bad))
    # Swap the payload only after validating the real pin and approval boundary.
    data = b"fictional"
    spec = (filename,url,len(data),hashlib.sha256(data).hexdigest())
    monkeypatch.setitem(eng.QWEN3,key,spec)
    monkeypatch.setattr(install,"download",lambda link,dest:Path(dest).write_bytes(data))
    monkeypatch.setattr(install,"install_llamacpp",lambda folder,spec:install.install_gguf(folder,spec))
    cfg.update(qwen_license="llamacpp:apache-2.0:"+spec[3],qwen_install_dir=str(confide_home))
    install.install_llm(cfg)
    assert (confide_home/filename).read_bytes()==data
    (confide_home/filename).write_bytes(b"other")
    with pytest.raises(install.InstallError):
        install.install_llm(cfg)
    assert (confide_home/filename).read_bytes()==b"other"


@pytest.mark.parametrize("key",["1.7","4","8"])
def test_qwen3_ollama_receipt(confide_home,monkeypatch,key):
    eng=install.engine
    monkeypatch.setattr(eng,"DATA",str(confide_home))
    monkeypatch.setattr(eng,"http_ok",lambda _:True)
    monkeypatch.setattr(install,"find_tool",lambda name:"/fake/ollama")
    calls=[]
    monkeypatch.setattr(install,"stream",lambda cmd,env=None:calls.append(cmd) or 0)
    monkeypatch.setattr(install,"fetch_json",lambda url:{"models":[{"name":calls[-1][2]}]})
    monkeypatch.setattr(install.components,"fetch",lambda url,dest,*args:dest.write_bytes(b"fixture"))
    monkeypatch.setattr(install.shutil,"disk_usage",lambda _:type("Space",(),{"free":20*10**9}))
    cfg=dict(llm_engine="ollama",qwen3=key,qwen_license="ollama:apache-2.0:"+eng.QWEN3[key][3])
    with pytest.raises(install.InstallError):
        install.install_llm(dict(cfg,ollama_model="qwen2.5:3b"))
    install.install_llm(cfg)
    assert eng.local_ollama_settings(cfg)[1]==calls[0][2]
    explicit = "qwen3:"+key+"b"
    assert eng.local_ollama_settings(dict(cfg,ollama_model=explicit))[1] == explicit
    with pytest.raises(RuntimeError):
        eng.local_ollama_settings(dict(cfg,qwen3="4" if key!="4" else "8"))


@pytest.mark.parametrize("route", ["llamacpp", "ollama"])
def test_qwen3_request_cleanup_on_failure(monkeypatch, route):
    import io
    eng = install.engine
    stopped = []
    monkeypatch.setattr(eng, "_SERVER", {"for":(route,"test"),"config":{"model":"qwen3-4b"}})
    monkeypatch.setattr(eng, "_stop_server", lambda:stopped.append(True))
    monkeypatch.setattr(eng, "_WORKERS", {})
    monkeypatch.setattr(eng, "cmd_detect", lambda _req: (_ for _ in ()).throw(RuntimeError()))
    monkeypatch.setattr(eng.sys,"stdin",io.StringIO('{"cmd":"detect"}\n{"cmd":"quit"}\n'))
    eng.serve()
    # Final shutdown always stops the supervisor, never a user-managed daemon.
    assert len(stopped) == (2 if route=="llamacpp" else 1)
