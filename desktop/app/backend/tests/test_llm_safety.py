"""Regression tests for truthful status and on-device-only Ollama use."""
import io
import json

import pytest

import engine
import install
import scan


def _capture_detection(monkeypatch, text="Mira Vale emailed mira.vale@example.com."):
    events = []
    monkeypatch.setattr(engine, "send", events.append)
    monkeypatch.setattr(scan, "hf_model_dir", lambda _: None)
    monkeypatch.setattr(engine, "llm_config", lambda settings: {
        "api": "openai", "url": "http://127.0.0.1:1", "health": "http://127.0.0.1:1/health",
        "model": "system"})
    engine.cmd_detect({"id": 1, "text": text, "lang": "en", "mode": "thorough",
                       "settings": {"llm_engine": "applefm"}})
    done = events[-1]
    result = next(s for s in done["steps"] if s["step"] == "llm")
    return done, result


@pytest.mark.parametrize("reply", [TimeoutError("fixture timeout"), "", "not JSON", "[42]"])
def test_failed_model_check_does_not_count_as_run(monkeypatch, reply):
    monkeypatch.setattr(engine, "http_ok", lambda url: True)
    def respond(*args, **kwargs):
        if isinstance(reply, Exception):
            raise reply
        return reply
    monkeypatch.setattr(engine.anonymize_mod(), "_llm_request", respond)
    done, result = _capture_detection(monkeypatch)
    assert result["status"] == "failed"
    assert result["reason"] == "language model did not answer"
    assert "llm" not in done["layers"]
    assert "regex" in done["layers"]


def test_a_successful_empty_array_is_still_a_success(monkeypatch):
    monkeypatch.setattr(engine, "http_ok", lambda url: True)
    monkeypatch.setattr(engine.anonymize_mod(), "_llm_request", lambda *a, **k: "[]")
    done, result = _capture_detection(monkeypatch)
    assert result["status"] == "ran"
    assert result["found"] == {}
    assert "llm" in done["layers"]


def test_one_failed_chunk_marks_entire_llm_stage_incomplete(monkeypatch):
    monkeypatch.setattr(engine, "http_ok", lambda url: True)
    hit = []
    def respond(*args, **kwargs):
        hit.append(1)
        if len(hit) == 2:
            raise TimeoutError("fixture timeout")
        return '[{"text":"Mira Vale","type":"PERSON"}]'
    monkeypatch.setattr(engine.anonymize_mod(), "_llm_request", respond)
    done, result = _capture_detection(monkeypatch, "Mira Vale. " * 390)
    assert len(hit) >= 2
    assert result["status"] == "failed"
    assert "llm" not in done["layers"]


@pytest.mark.parametrize("model,url", [
    ("deepseek:cloud", "http://127.0.0.1:11434"),
    ("model: CLOUD ", "http://127.0.0.1:11434"),
    ("model:7b", "https://example.invalid"),
    ("model:7b", "http://localhost:11434/extra"),
])
def test_bad_ollama_config_is_rejected_before_io(monkeypatch, model, url):
    def forbidden(*args, **kwargs):
        pytest.fail("No network or daemon startup expected")
    monkeypatch.setattr(engine, "http_ok", forbidden)
    monkeypatch.setattr(engine.urllib.request, "urlopen", forbidden)
    monkeypatch.setattr(engine.subprocess, "Popen", forbidden)
    cfg = {"llm_engine": "ollama", "ollama_url": url, "ollama_model": model}
    with pytest.raises(RuntimeError, match=engine.OLLAMA_LOCAL_ONLY):
        engine.llm_config(cfg)
    assert engine.llm_ready(cfg) is False


@pytest.mark.parametrize("metadata,error", [
    ({"name": "myalias:latest", "remote_host": "example.invalid", "size": 515}, engine.OLLAMA_LOCAL_ONLY),
    ({"name": "myalias:latest", "remote_model": "cloud-model", "size": 515}, engine.OLLAMA_LOCAL_ONLY),
    ({"name": "myalias:latest", "size": 0}, engine.OLLAMA_LOCAL_ONLY),
    ({"name": "different:latest", "size": 300000000}, "not installed"),
    ({"name": "myalias:latest", "size": 300000000}, None),
])
def test_ollama_inventory_is_checked_without_sending_text(monkeypatch, metadata, error):
    monkeypatch.setattr(engine, "http_ok", lambda url: True)
    def inventory(url, timeout):
        assert url == "http://127.0.0.1:11434/api/tags"
        return io.BytesIO(json.dumps({"models": [metadata]}).encode())
    monkeypatch.setattr(engine.urllib.request, "urlopen", inventory)
    cfg = {"llm_engine": "ollama", "ollama_model": "myalias"}
    if error:
        with pytest.raises(RuntimeError, match=error):
            engine.llm_config(cfg)
        assert not engine.llm_ready(cfg)
    else:
        assert engine.llm_config(cfg)["model"] == "myalias"
        assert engine.llm_ready(cfg)


def test_installer_rejects_cloud_before_pull(monkeypatch):
    monkeypatch.setattr(install, "find_tool", lambda _: "/usr/local/bin/ollama")
    def forbidden(*args, **kwargs):
        pytest.fail("No pull expected")
    monkeypatch.setattr(install, "stream", forbidden)
    with pytest.raises(install.InstallError, match="Only local Ollama"):
        install.install_ollama({"ollama_model": "some-cloud"})
