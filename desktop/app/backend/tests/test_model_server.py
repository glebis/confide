"""The model server belongs to the app: private port, one-time key, same lifetime.

A stand-in llama-server records what it receives. Synthetic text only.
"""
import http.server
import json
import os
import signal
import stat
import sys
import threading
import time

import pytest

import engine as engine_module
from test_engine import Engine, detect

pytestmark = pytest.mark.skipif(os.name != "posix", reason="the stand-in server is a shebang script")

STUB = r'''#!%s
import http.server, json, os, sys
log = os.path.join(os.path.dirname(os.path.dirname(__file__)), "log")
assert "OPENAI_API_KEY" not in os.environ
def note(**row):
    with open(log, "a") as f:
        f.write(json.dumps(row) + "\n")
port = int(sys.argv[sys.argv.index("--port") + 1])
class H(http.server.BaseHTTPRequestHandler):
    def reply(self, body):
        self.send_response(200); self.end_headers(); self.wfile.write(json.dumps(body).encode())
    def do_GET(self):
        self.reply({"status": "ok"})
    def do_POST(self):
        self.rfile.read(int(self.headers["Content-Length"]))
        note(auth=self.headers.get("Authorization"))
        self.reply({"choices": [{"message": {"content": "[]"}}]})
    def log_message(self, *a):
        pass
server = http.server.HTTPServer(("127.0.0.1", port), H)
note(pid=os.getpid(), port=port, key=os.environ.get("LLAMA_API_KEY"), argv=sys.argv)
server.serve_forever()
'''


@pytest.fixture()
def stub(tmp_path, monkeypatch):
    bindir = tmp_path / "bin"
    bindir.mkdir()
    exe = bindir / "llama-server"
    exe.write_text(STUB % sys.executable)
    exe.chmod(exe.stat().st_mode | stat.S_IXUSR)
    model = tmp_path / "model.gguf"
    model.write_bytes(b"fixture")
    log = tmp_path / "log"
    monkeypatch.setenv("PATH", f"{bindir}{os.pathsep}{os.environ['PATH']}")
    monkeypatch.setenv("OPENAI_API_KEY", "fixture-cloud-key")

    def rows():
        return [json.loads(line) for line in log.read_text().splitlines()] if log.exists() else []
    return {"llm_engine": "llamacpp", "llm_model_path": str(model)}, rows


def alive(pid):
    try:
        os.kill(pid, 0)
    except ProcessLookupError:
        return False
    try:  # a container without an init process keeps exited orphans as zombies
        with open(f"/proc/{pid}/stat") as f:
            return f.read().rsplit(")", 1)[1].split()[0] != "Z"
    except OSError:
        return True


def wait_gone(pid, seconds=10):
    deadline = time.monotonic() + seconds
    while alive(pid) and time.monotonic() < deadline:
        time.sleep(0.05)
    return not alive(pid)


def llm_step(done):
    return next(s for s in done["steps"] if s["step"] == "llm")


@pytest.mark.parametrize("ending", ["quit", "kill", "quit then kill"])
def test_server_stops_with_the_engine(confide_home, stub, ending):
    settings, rows = stub
    eng = Engine(confide_home)
    eng.wait_ready()
    for _ in range(2):
        _, done, _ = detect(eng, "Synthetic text.", lang="en", mode="thorough", settings=settings)
        assert llm_step(done)["status"] == "ran"
    started = [r for r in rows() if "pid" in r]
    assert len(started) == 1, "the second check reuses the same server"
    assert alive(started[0]["pid"])
    if ending != "kill":
        eng.send({"cmd": "quit"})
    if ending != "quit":
        eng.p.send_signal(signal.SIGKILL)
    eng.p.wait(15)
    assert wait_gone(started[0]["pid"])


def test_private_port_and_one_time_key(confide_home, stub):
    settings, rows = stub
    received = []

    class Squatter(http.server.BaseHTTPRequestHandler):
        def do_GET(self):
            received.append(self.path)
            self.send_response(200)
            self.end_headers()
        do_POST = do_GET

        def log_message(self, *a):
            pass
    try:
        other = http.server.HTTPServer(("127.0.0.1", 8737), Squatter)
    except OSError:
        pytest.skip("port 8737 is in use here")
    threading.Thread(target=other.serve_forever, daemon=True).start()
    keys = []
    try:
        for _ in range(2):
            eng = Engine(confide_home)
            eng.wait_ready()
            detect(eng, "Synthetic text.", lang="en", mode="thorough", settings=settings)
            eng.close()
            server = [r for r in rows() if "pid" in r][-1]
            request = [r for r in rows() if "auth" in r][-1]
            assert len(server["key"]) >= 32 and request["auth"] == "Bearer " + server["key"]
            assert server["key"] not in " ".join(server["argv"])
            keys.append(server["key"])
    finally:
        other.shutdown()
        other.server_close()
    assert received == [] and keys[0] != keys[1]


def test_another_program_on_the_port_gets_no_text(confide_home, stub, monkeypatch):
    """Our server cannot take the port and exits; the stranger there answers health checks."""
    settings, _ = stub
    posts = []

    class Stranger(http.server.BaseHTTPRequestHandler):
        def do_GET(self):
            time.sleep(1)  # our server has lost the port and exited by now
            self.send_response(200)
            self.end_headers()

        def do_POST(self):
            posts.append(self.path)
            self.send_response(200)
            self.end_headers()

        def log_message(self, *a):
            pass
    other = http.server.HTTPServer(("127.0.0.1", 0), Stranger)
    threading.Thread(target=other.serve_forever, daemon=True).start()
    monkeypatch.setattr(engine_module, "_free_port", lambda: other.server_address[1])
    try:
        with pytest.raises(RuntimeError, match="did not answer"):
            engine_module.llm_config(settings)
    finally:
        other.shutdown()
        other.server_close()
    assert posts == [] and engine_module._SERVER is None


def test_changing_the_model_restarts_the_server(stub, tmp_path):
    settings, rows = stub
    first = engine_module.llm_config(settings)
    pid = rows()[-1]["pid"]
    other = tmp_path / "other.gguf"
    other.write_bytes(b"fixture")
    try:
        second = engine_module.llm_config({**settings, "llm_model_path": str(other)})
        assert first["key"] != second["key"] and wait_gone(pid)
        assert str(other) in rows()[-1]["argv"]
    finally:
        engine_module._stop_server()
    assert wait_gone(rows()[-1]["pid"])


# ---------------------------------------------------------------- pattern tool missing

def test_missing_pattern_packages_count_as_not_checked(monkeypatch):
    """English Fast is patterns only, so a partial pattern check must not look complete."""
    events = []
    monkeypatch.setattr(engine_module, "send", events.append)
    monkeypatch.setattr(engine_module.anonymize_mod(), "missing_packages", lambda layers: ["scrubadub"])
    engine_module.cmd_detect({"id": 1, "text": "On 12.03.2024 call 07700 900123.", "lang": "en", "mode": "fast"})
    done = events[-1]
    assert done["layers"] == [] and done["skipped"] == {"regex": "not installed"}
    assert done["steps"][0]["status"] == "skipped"


def test_pattern_layer_needs_both_packages():
    assert set(engine_module.LAYERS["regex"]["imports"]) == {"phonenumbers", "scrubadub"}


def test_worker_reports_a_missing_tool_as_not_installed(monkeypatch, tmp_path):
    """A Python picked from a scan may lose the packages later."""
    broken = tmp_path / "scrubadub"
    broken.mkdir()
    (broken / "__init__.py").write_text("raise ImportError('fixture')\n")
    base = engine_module.guarded_env()
    monkeypatch.setattr(engine_module, "guarded_env", lambda extra=None: {
        **base, "PYTHONPATH": str(tmp_path) + os.pathsep + base["PYTHONPATH"]})
    worker = engine_module.Worker("regex", sys.executable)
    try:
        with pytest.raises(RuntimeError, match="^not installed$"):
            worker.run("Synthetic text.")
    finally:
        worker.p.kill()


@pytest.mark.parametrize("ram,size,route,expected",[
    (8,"1.7","llamacpp",False), (16,"4","llamacpp",True),
    (16,"8","llamacpp",False), (24,"8","llamacpp",True),
    (32,"4","ollama",False), (32,"4","applefm",False),
])
def test_preload_only_selected_private_model(monkeypatch, tmp_path, ram, size, route, expected):
    calls=[]
    monkeypatch.setattr(engine_module,"_SERVER",None)
    monkeypatch.setattr(engine_module,"DATA",str(tmp_path))
    (tmp_path/"bin").mkdir()
    (tmp_path/"bin/llama-server").touch()
    (tmp_path/"models").mkdir()
    model = tmp_path/"models"/engine_module.QWEN3[size][0]
    model.write_bytes(b"fixture")
    spec = list(engine_module.QWEN3[size])
    spec[2] = model.stat().st_size
    monkeypatch.setitem(engine_module.QWEN3,size,tuple(spec))
    pressure=2
    monkeypatch.setattr(engine_module.subprocess,"check_output",lambda *a,**kw:f"{ram<<30} {pressure}")
    monkeypatch.setattr(engine_module,"llm_config",lambda settings,**kw:calls.append(kw))
    cfg={"llm_engine":route,"qwen3":size}
    engine_module._prepare_qwen(["gliner","llm"],cfg)
    pressure=1
    engine_module._prepare_qwen(["regex"],cfg)
    engine_module._prepare_qwen(["gliner","llm"],dict(cfg,llm_model_path="/manual.gguf"))
    assert not calls
    engine_module._prepare_qwen(["gliner","llm"],cfg)
    assert calls == ([{"defer":True}] if expected else [])


def test_delayed_ready_reuses_private_process(confide_home,stub,monkeypatch):
    cfg, rows = stub
    monkeypatch.setattr(engine_module,"_SERVER",None)
    try:
        assert engine_module.llm_config(cfg,defer=True) is None
        assert "pending" in engine_module._SERVER
        config=engine_module.llm_config(cfg)
        assert "pending" not in engine_module._SERVER
        assert engine_module.http_ok(config["health"])
        assert len([r for r in rows() if "pid" in r])==1
    finally:
        engine_module._stop_server()


def test_dead_deferred_process_never_releases_text(monkeypatch):
    class Dead:
        def poll(self):
            return 1
    monkeypatch.setattr(engine_module,"_stop_server",lambda:None)
    monkeypatch.setattr(engine_module,"http_ok",lambda url:pytest.fail("dead server"))
    with pytest.raises(RuntimeError,match="did not answer"):
        engine_module._await_server(dict(proc=Dead(),config={},pending=1))

def test_prelaunch_wait_budget_starts_on_demand(monkeypatch):
    class Live:
        def poll(self):
            return None
    clock = iter([1000,1001])
    ready = iter([False, True])
    monkeypatch.setattr(engine_module.time,"monotonic",lambda:next(clock))
    monkeypatch.setattr(engine_module.time,"sleep",lambda delay:None)
    monkeypatch.setattr(engine_module,"http_ok",lambda url:next(ready))
    server = dict(proc=Live(),config={"health":"local"},pending=120)
    assert engine_module._await_server(server) == server["config"]
    assert "pending" not in server
