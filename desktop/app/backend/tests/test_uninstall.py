"""Sizes and Remove: only what the app installed is measured and deleted."""
import json
import os

import pytest

import engine
import install


@pytest.fixture()
def home(confide_home, monkeypatch, tmp_path):
    monkeypatch.setattr(engine, "DATA", str(confide_home))
    monkeypatch.setattr(engine, "ENVS", os.path.join(str(confide_home), "envs"))
    hub = tmp_path / "hf"
    hub.mkdir()
    monkeypatch.setenv("HF_HUB_CACHE", str(hub))
    sent = []
    monkeypatch.setattr(engine, "send", sent.append)
    return confide_home, hub, sent


def make_venv(root, env, size=1000):
    bindir = os.path.join(root, "envs", env, "bin")
    os.makedirs(bindir)
    with open(os.path.join(bindir, "python"), "wb") as f:
        f.write(b"x" * size)
    return os.path.join(root, "envs", env)


def test_core_layers_are_never_removable(home):
    assert engine.owned_paths("regex", {}) == []
    assert engine.owned_paths("natasha", {}) == []


def test_app_venv_is_owned_and_sized(home):
    root, _hub, _ = home
    venv = make_venv(str(root), "philter", 1234)
    assert engine.owned_paths("philter", {}) == [venv]
    assert engine.disk_bytes([venv]) == 1234


def test_found_install_is_not_owned(home, tmp_path):
    root, _hub, _ = home
    make_venv(str(root), "philter")
    other = tmp_path / "elsewhere" / "python"
    other.parent.mkdir()
    other.write_text("")
    assert engine.owned_paths("philter", {"layer_python": {"philter": str(other)}}) == []


def test_shared_model_counts_only_when_recorded(home):
    root, hub, _ = home
    venv = make_venv(str(root), "gliner")
    model = engine.hf_model_dir(engine.LAYERS["gliner"]["hf"])
    os.makedirs(model)
    assert engine.owned_paths("gliner", {}) == [venv]
    install.record_download("gliner", model)
    assert engine.owned_paths("gliner", {}) == [venv, model]


def test_manifest_cannot_point_outside_the_model_cache(home, tmp_path):
    root, _hub, _ = home
    victim = tmp_path / "precious"
    victim.mkdir()
    (root / engine.MANIFEST).write_text(json.dumps({"gliner": [str(victim)]}))
    assert str(victim) not in engine.owned_paths("gliner", {})


def test_symlinks_are_not_followed_or_double_counted(home, tmp_path):
    d = tmp_path / "m"
    d.mkdir()
    (d / "blob").write_bytes(b"y" * 500)
    os.symlink(d / "blob", d / "link")
    os.link(d / "blob", d / "hard")
    assert engine.disk_bytes([str(d)]) == 500


def test_uninstall_removes_venv_and_recorded_model(home):
    root, _hub, sent = home
    venv = make_venv(str(root), "gliner", 10)
    model = engine.hf_model_dir(engine.LAYERS["gliner"]["hf"])
    os.makedirs(model)
    install.record_download("gliner", model)
    engine.cmd_uninstall({"id": 7, "layer": "gliner", "settings": {}})
    assert not os.path.exists(venv) and not os.path.exists(model)
    assert sent[-1] == {"id": 7, "event": "done", "removed": "gliner", "ok": True, "freed": 10}
    assert "gliner" not in engine.read_manifest()


def test_uninstall_keeps_unrecorded_shared_model(home):
    root, _hub, _ = home
    make_venv(str(root), "gliner")
    model = engine.hf_model_dir(engine.LAYERS["gliner"]["hf"])
    os.makedirs(model)
    engine.cmd_uninstall({"id": 1, "layer": "gliner", "settings": {}})
    assert os.path.isdir(model)


def test_llm_other_engines_are_not_removable(home):
    root, _hub, _ = home
    os.makedirs(os.path.join(str(root), "bin"))
    assert engine.owned_paths("llm", {"llm_engine": "ollama"}) == []
    assert engine.owned_paths("llm", {"llm_engine": "llamacpp"}) == [os.path.join(str(root), "bin")]


def test_status_reports_sizes(home, monkeypatch):
    root, _hub, sent = home
    make_venv(str(root), "philter", 42)
    monkeypatch.setattr(engine, "layer_ready", lambda name, s: False)
    engine.cmd_status({"id": 3, "settings": {}})
    tools = sent[-1]["tools"]
    assert tools["philter"] == {"download_mb": engine.DOWNLOAD_MB["philter"], "bytes": 42, "removable": True}
    assert tools["regex"]["removable"] is False and tools["regex"]["bytes"] is None
    assert tools["llm"]["download_mb"] == engine.DOWNLOAD_MB["llm"]
