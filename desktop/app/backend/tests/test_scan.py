"""The scan for existing installs: finds tools under a fake home, never changes anything."""

import json
import os
import sys

import pytest

HERE = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
sys.path.insert(0, HERE)

import engine  # noqa: E402
import scan  # noqa: E402


def fake_python(path, mods, versions=None, python=(3, 11, 4)):
    """An executable that answers the probe like an interpreter with `mods` installed."""
    os.makedirs(os.path.dirname(path), exist_ok=True)
    every = sorted({m for need, _ in scan.PY_LAYERS.values() for m in need})
    reply = {"python": list(python), "mods": {m: m in mods for m in every},
             "versions": versions or {}}
    with open(path, "w") as f:
        f.write("#!/bin/sh\ncat <<'EOF'\n%s\nEOF\n" % json.dumps(reply))
    os.chmod(path, 0o755)
    return path


def tree(root):
    out = {}
    for d, _, files in os.walk(root):
        for name in files:
            p = os.path.join(d, name)
            st = os.lstat(p)
            out[p] = (st.st_size, st.st_mtime_ns)
    return out


@pytest.fixture
def home(tmp_path, monkeypatch):
    monkeypatch.setattr(scan, "HOME", str(tmp_path))
    monkeypatch.setenv("HF_HUB_CACHE", str(tmp_path / "hub"))
    monkeypatch.setenv("PATH", str(tmp_path / "bin"))
    (tmp_path / "bin").mkdir()
    return tmp_path


def only(monkeypatch, *pythons):
    monkeypatch.setattr(scan, "python_candidates", lambda root=None, data=None: list(pythons))


def entry(items, layer):
    return next(i for i in items if i["layer"] == layer)


def test_discovers_confide_envs_project_venv_and_pyenv(home):
    a = fake_python(str(home / ".confide" / "envs" / "gliner" / "bin" / "python"), [])
    b = fake_python(str(home / "repo" / ".venv" / "bin" / "python"), [])
    c = fake_python(str(home / ".pyenv" / "versions" / "3.12.1" / "bin" / "python"), [])
    found = dict(scan.python_candidates(root=str(home / "repo"), data=str(home / ".confide")))
    assert found[a] == "CONFIDE" and found[b] == "project venv" and found[c] == "pyenv"


def test_gliner_needs_its_model_before_it_is_usable(home, monkeypatch):
    py = fake_python(str(home / "envs" / "g" / "bin" / "python"), ["gliner", "google.protobuf"],
                     {"gliner": "0.2.30"})
    only(monkeypatch, (py, "conda"))
    item = entry(scan.scan_python({}), "gliner")
    assert item["found"] and not item["usable"]
    assert "not downloaded" in item["reason"]

    snapshot = home / "hub" / "models--urchade--gliner_multi_pii-v1" / "snapshots" / "rev"
    snapshot.mkdir(parents=True)
    (snapshot / "config.json").write_text("{}")
    (snapshot / "model.safetensors").touch()
    assert not entry(scan.scan_python({}), "gliner")["usable"]
    (snapshot / "model.safetensors").write_bytes(b"fixture")
    item = entry(scan.scan_python({}), "gliner")
    assert item["usable"] and item["version"] == "0.2.30"
    assert item["use"] == {"layer_python": {"gliner": py}}


def test_a_partial_install_says_what_is_missing(home, monkeypatch):
    py = fake_python(str(home / "p" / "bin" / "python"), ["phonenumbers"])
    only(monkeypatch, (py, "Homebrew"))
    item = entry(scan.scan_python({}), "regex")
    assert not item["found"] and "scrubadub" in item["reason"] and item["where"] == py


def test_old_python_is_found_but_not_usable(home, monkeypatch):
    py = fake_python(str(home / "old" / "bin" / "python"), ["natasha"], python=(3, 7, 9))
    only(monkeypatch, (py, "pyenv"))
    item = entry(scan.scan_python({}), "natasha")
    assert item["found"] and not item["usable"] and "too old" in item["reason"]


def test_confide_env_wins_over_others(home, monkeypatch):
    other = fake_python(str(home / "c" / "bin" / "python"), ["natasha"])
    ours = fake_python(str(home / ".confide" / "envs" / "x" / "bin" / "python"), ["natasha"])
    only(monkeypatch, (other, "conda"), (ours, "CONFIDE"))
    assert entry(scan.scan_python({}), "natasha")["where"] == ours


def test_ollama_models_come_from_manifests_when_the_server_is_off(home, monkeypatch):
    fake_python(str(home / "bin" / "ollama"), [])
    monkeypatch.setattr(scan, "_find_tool", lambda name, extra=(): str(home / "bin" / name)
                        if (home / "bin" / name).exists() else None)
    m = home / ".ollama" / "models" / "manifests" / "registry.ollama.ai" / "library" / "qwen2.5"
    m.mkdir(parents=True)
    (m / "3b").write_text("{}")
    item = scan.scan_ollama(get_tags=lambda: None)
    assert item["usable"] and item["use"] == {"llm_engine": "ollama", "ollama_model": "qwen2.5:3b"}


def test_llamacpp_needs_both_the_server_and_a_model(home, monkeypatch):
    monkeypatch.setattr(scan, "_find_tool", lambda name, extra=(): str(home / "bin" / name)
                        if (home / "bin" / name).exists() else None)
    models = home / ".confide" / "models"
    models.mkdir(parents=True)
    (models / "tiny.gguf").write_bytes(b"x" * 10)
    (models / "mmproj-vision.gguf").write_bytes(b"x")
    item = scan.scan_llamacpp(str(home / ".confide"))
    assert item["found"] and not item["usable"] and "llama-server" in item["reason"]
    assert item["models"] == [str(models / "tiny.gguf")]

    fake_python(str(home / "bin" / "llama-server"), [])
    item = scan.scan_llamacpp(str(home / ".confide"))
    assert item["usable"] and item["use"]["llm_model_path"] == str(models / "tiny.gguf")


def test_scanning_changes_nothing(home, monkeypatch):
    fake_python(str(home / ".confide" / "envs" / "gliner" / "bin" / "python"), ["gliner"])
    (home / ".confide" / "models").mkdir(parents=True)
    (home / ".confide" / "models" / "a.gguf").write_bytes(b"gguf")
    before = tree(str(home))
    monkeypatch.setattr(scan, "_conda_roots", lambda: [])
    items = scan.scan_all({}, root=str(home), data=str(home / ".confide"), get_tags=lambda: None)
    assert {i["layer"] for i in items} >= {"regex", "natasha", "gliner", "llm"}
    assert tree(str(home)) == before


def test_engine_runs_a_layer_with_the_chosen_python(tmp_path):
    py = fake_python(str(tmp_path / "bin" / "python"), [])
    assert engine.python_for("gliner", {"layer_python": {"gliner": py}}) == py
    assert engine.uses_found_python("natasha", {"layer_python": {"natasha": py}})
    # A path that no longer exists falls back to CONFIDE's own environment.
    gone = {"layer_python": {"natasha": str(tmp_path / "missing")}}
    assert engine.python_for("natasha", gone) == sys.executable


def test_engine_uses_the_chosen_gguf(tmp_path):
    gguf = tmp_path / "m.gguf"
    gguf.write_bytes(b"x")
    assert engine.llamacpp_model({"llm_model_path": str(gguf)}) == str(gguf)
    assert engine.llamacpp_model({}).endswith("qwen2.5-3b-instruct-q4_k_m.gguf")


def test_cloud_models_are_never_offered(home, monkeypatch):
    fake_python(str(home / "bin" / "ollama"), [])
    monkeypatch.setattr(scan, "_find_tool", lambda name, extra=(): str(home / "bin" / name))
    item = scan.scan_ollama(get_tags=lambda: ["deepseek-v4.1-flash:cloud", "gpt-oss:120b-cloud"])
    assert not item["usable"] and "cloud" in item["reason"] and item["models"] == []
    item = scan.scan_ollama(get_tags=lambda: ["gpt-oss:120b-cloud", "gemma2:2b"])
    assert item["use"]["ollama_model"] == "gemma2:2b"


def test_a_venv_counts_apart_from_its_base_python(home):
    base = fake_python(str(home / "base" / "bin" / "python3"), [])
    venv = home / ".confide" / "envs" / "v"
    (venv / "bin").mkdir(parents=True)
    (venv / "pyvenv.cfg").write_text("home = %s\n" % (home / "base" / "bin"))
    os.symlink(base, venv / "bin" / "python")
    found = [p for p, _ in scan.python_candidates(data=str(home / ".confide"))]
    assert str(venv / "bin" / "python") in found


def test_an_install_the_engine_already_uses_is_marked_in_use(tmp_path):
    own = {"layer": "natasha", "where": sys.executable, "usable": True, "use": {}}
    assert engine.in_use(own, {})
    venv = fake_python(str(tmp_path / "v" / "bin" / "python"), [])
    assert not engine.in_use({"layer": "natasha", "where": venv, "usable": True}, {})
    fm = {"layer": "llm", "usable": True, "use": {"llm_engine": "applefm"}}
    assert engine.in_use(fm, {"llm_engine": "applefm"}) and not engine.in_use(fm, {})
