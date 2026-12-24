"""Shared pytest fixtures for the CONFIDE backend tests."""
import os
import sys

import pytest

HERE = os.path.dirname(os.path.abspath(__file__))
BACKEND = os.path.dirname(HERE)
if BACKEND not in sys.path:
    sys.path.insert(0, BACKEND)


@pytest.fixture()
def confide_home(tmp_path, monkeypatch):
    """Point every CONFIDE path at a throwaway directory.

    Any test that could touch ~/.confide (install, envs, models, bin) must use
    this so it never reads or writes the real user home.
    """
    home = tmp_path / "confide-home"
    home.mkdir()
    monkeypatch.setenv("CONFIDE_HOME", str(home))
    return home
