"""Tests for the install plumbing inside engine.py (cmd_install).

The engine runs under netguard with HF_HUB_OFFLINE=1. install.py must not inherit
either, or the approved downloads would be blocked. These tests check the
environment the engine hands to install.py without actually installing anything.
"""
import os

import engine


def test_install_env_strips_guard_and_offline(monkeypatch):
    guard = engine.GUARD
    monkeypatch.setenv("PYTHONPATH", os.pathsep.join([guard, engine.HERE, engine.SRC]))
    monkeypatch.setenv("HF_HUB_OFFLINE", "1")
    monkeypatch.setenv("TRANSFORMERS_OFFLINE", "1")
    monkeypatch.setenv("HF_DATASETS_OFFLINE", "1")

    env = engine.install_env()

    paths = env.get("PYTHONPATH", "").split(os.pathsep) if env.get("PYTHONPATH") else []
    assert os.path.abspath(guard) not in [os.path.abspath(p) for p in paths]
    assert os.path.abspath(engine.HERE) in [os.path.abspath(p) for p in paths]
    for key in ("HF_HUB_OFFLINE", "TRANSFORMERS_OFFLINE", "HF_DATASETS_OFFLINE"):
        assert key not in env
    assert env["CONFIDE_GUARDED"] == "0"


def test_install_env_keeps_home(monkeypatch, tmp_path):
    monkeypatch.setenv("CONFIDE_HOME", str(tmp_path))
    # DATA was computed at import time; mirror what the engine actually exports.
    monkeypatch.setattr(engine, "DATA", str(tmp_path))
    env = engine.install_env()
    assert env["CONFIDE_HOME"] == str(tmp_path)
    assert env["PYTHONIOENCODING"] == "utf-8"
