"""Tests for the netguard network guard as used by the engine.

These prove two privacy guarantees from the handoff:

1. Inside a process started like the engine (`serve` with netguard on
   PYTHONPATH, CONFIDE_GUARDED=1), an outbound connect to 1.1.1.1:443 raises and
   a connect to 127.0.0.1 is allowed.
2. `engine.py serve` refuses to start (exit 3) when the guard cannot load, so
   text is never processed without it.
"""
import os
import subprocess
import sys

import engine

HERE = os.path.dirname(os.path.abspath(__file__))
BACKEND = os.path.dirname(HERE)
ROOT = os.path.dirname(os.path.dirname(BACKEND))
ENGINE = os.path.join(BACKEND, "engine.py")
GUARD = os.path.join(BACKEND, "netguard")

# A probe run in a child launched exactly the way `engine.py serve` launches
# itself: engine.guarded_env() with the guard on PYTHONPATH as sitecustomize.
_PROBE = r"""
import json, socket
result = {}
import engine
result["guard_active"] = engine.guard_active()
s = socket.socket()
try:
    s.connect(("1.1.1.1", 443))
    result["outbound"] = "connected"
except Exception as e:
    result["outbound"] = type(e).__name__
try:
    s2 = socket.socket()
    s2.connect(("127.0.0.1", 9))
    result["loopback"] = "connected"
except ConnectionRefusedError:
    result["loopback"] = "refused"   # reachable address, nothing listening
except Exception as e:
    result["loopback"] = type(e).__name__
print(json.dumps(result))
"""


def _guarded_env(confide_home):
    env = engine.guarded_env({"CONFIDE_GUARDED": "1", "CONFIDE_HOME": str(confide_home)})
    return env


def test_guard_blocks_outbound_allows_loopback(confide_home):
    probe = subprocess.run([sys.executable, "-c", _PROBE], capture_output=True,
                           text=True, env=_guarded_env(confide_home), timeout=30)
    assert probe.returncode == 0, probe.stderr
    import json
    result = json.loads(probe.stdout.strip().splitlines()[-1])
    assert result["guard_active"] is True
    assert result["outbound"] == "NetworkBlocked"
    assert result["loopback"] == "refused"


def test_guard_blocks_dns_lookup(confide_home):
    code = (
        "import socket\n"
        "try:\n"
        "    socket.getaddrinfo('example.com', 80)\n"
        "    print('resolved')\n"
        "except Exception as e:\n"
        "    print(type(e).__name__)\n"
    )
    probe = subprocess.run([sys.executable, "-c", code], capture_output=True,
                           text=True, env=_guarded_env(confide_home), timeout=30)
    assert probe.stdout.strip() == "NetworkBlocked"


def test_serve_exits_3_when_guard_cannot_load(confide_home):
    # A PYTHONPATH with no netguard directory: sitecustomize never loads, so the
    # guarded process must fail closed with exit code 3 instead of serving text.
    env = dict(os.environ)
    env["PYTHONPATH"] = BACKEND
    env["CONFIDE_GUARDED"] = "1"
    env["CONFIDE_HOME"] = str(confide_home)
    proc = subprocess.run([sys.executable, ENGINE, "serve"], input="",
                          capture_output=True, text=True, env=env, timeout=30)
    assert proc.returncode == 3
    assert "guard" in proc.stdout.lower() or "guard" in proc.stderr.lower()


def test_serve_re_execs_without_guarded_flag(confide_home):
    # Without CONFIDE_GUARDED, serve re-execs itself once with the guard on
    # PYTHONPATH rather than failing. It should then answer "ready".
    env = dict(os.environ)
    env["PYTHONPATH"] = os.path.join(ROOT, "src")
    env.pop("CONFIDE_GUARDED", None)
    env["CONFIDE_HOME"] = str(confide_home)
    proc = subprocess.run([sys.executable, ENGINE, "serve"], input='{"cmd":"quit"}\n',
                          capture_output=True, text=True, env=env, timeout=60)
    assert proc.returncode == 0
    assert '"event": "ready"' in proc.stdout


def test_worker_environment_drops_inherited_secrets_and_imports(monkeypatch):
    for name in ("OPENAI_API_KEY", "HTTPS_PROXY", "UNRELATED_TOKEN", "PYTHONPATH"):
        monkeypatch.setenv(name, "synthetic-untrusted")
    assert all("synthetic-untrusted" not in v for v in engine.guarded_env().values())


def test_datagram_destinations_are_guarded(confide_home):
    probe = """
import socket, sitecustomize
s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
dest = ("192.0.2.1", 9)
calls = [lambda: s.sendto(b"", dest)]
if hasattr(s, "sendmsg"):
    calls.append(lambda: s.sendmsg([b""], [], 0, dest))
for call in calls:
    try:
        call()
    except sitecustomize.NetworkBlocked:
        continue
    raise AssertionError("guard missing")
"""
    subprocess.run([sys.executable, "-c", probe], env=_guarded_env(confide_home),
                   timeout=15, check=True)
