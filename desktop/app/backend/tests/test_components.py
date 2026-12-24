"""Offline installer contracts. The online path is an explicit opt-in CI job."""
import hashlib
import json
import re
import subprocess
from pathlib import Path
import pytest
import components as c
import install

def test_reject_corrupt_asset_without_publishing(tmp_path):
    target=tmp_path/"weights"
    with pytest.raises(ValueError):
        c.fetch("unused",target,3,hashlib.sha256(b"abc").hexdigest(),
                lambda _,path:Path(path).write_bytes(b"bad"))
    assert not target.exists()


def test_opf_download_is_only_transformers(monkeypatch,tmp_path):
    calls=[]
    monkeypatch.setattr(c,"fetch",lambda url,dest,size,digest,download:calls.append((url,size)))
    c.assets(tmp_path,"opf",None)
    assert 2_800_000_000 < sum(n for _,n in calls) < 2_900_000_000
    assert len([u for u,n in calls if u.endswith("model.safetensors")])==1
    assert all("/onnx/" not in u and "/original/" not in u and "/main/" not in u for u,n in calls)


@pytest.mark.parametrize("layer",list(c.REPOS))
def test_locks_and_offline_failure(layer,tmp_path,monkeypatch):
    lines=(c.ROOT/(layer+".txt")).read_text().splitlines()
    assert lines and all(re.fullmatch(r"(?:[\w.-]+==[\w.+-]+|https://github.com/explosion/spacy-models/releases/download/[^ ]+) --hash=sha256:[a-f0-9]{64}",line) for line in lines)
    monkeypatch.setattr(c,"assets",lambda *args:None)
    monkeypatch.setattr(c.subprocess,"run",lambda *a,**kw:subprocess.CompletedProcess(a,0,'{"ready":true}\n{"error":"failed"}\n'))
    with pytest.raises(ValueError):
        c.install(tmp_path,layer,"python",lambda cmd:0,None,install.engine)
    assert not c.ready(tmp_path,layer)


def test_philter_no_false_ready(tmp_path):
    (tmp_path/".verified").write_text(c.fingerprint("philter"))
    assert not c.ready(tmp_path,"philter")


def test_ollama_bad_digest_rejected_before_import(monkeypatch,confide_home):
    monkeypatch.setattr(install.engine,"http_ok",lambda _:True)
    monkeypatch.setattr(install,"download",lambda url,dest:Path(dest).write_bytes(b"bad"))
    monkeypatch.setattr(install,"stream",lambda *a,**kw:pytest.fail("pull"))
    monkeypatch.setattr(install,"find_tool",lambda name:"/fake/ollama")
    token=f"ollama:{install.QWEN_REVISION}:{install.QWEN_SHA256}"
    with pytest.raises(ValueError,match="checksum"):
        install.install_llm(dict(llm_engine="ollama",qwen_license=token))


@pytest.mark.parametrize("layer",["opf","gliner"])
def test_maximum_uses_managed_hub_even_when_shared_cache_empty(layer,monkeypatch):
    import engine
    import scan
    events=[]
    monkeypatch.setattr(engine,"send",events.append)
    monkeypatch.setattr(engine,"preset",lambda _:{"name":"English","maximum":[layer],"thorough":[layer]})
    monkeypatch.setattr(engine,"uses_found_python",lambda *_:False)
    monkeypatch.setattr(scan,"hf_model_dir",lambda _:pytest.fail("access to shared cache"))
    class W:
        def run(self,text):
            return [(0,3,"PRIVATE_PERSON" if layer=="opf" else "PERSON")]
    monkeypatch.setattr(engine,"worker",lambda *_:W())
    engine.cmd_detect(dict(id=7,text="Pat Example",lang="en",mode="maximum"))
    assert events[-1]["layers"]==[layer]
    assert [e["spans"] for e in events if e.get("event")=="spans"][-1][0][2]=="PERSON"


def test_worker_rejects_same_size_change(tmp_path, monkeypatch):
    repo = c.REPOS["opf"][0]
    root = c.repo_dir(tmp_path,repo)
    monkeypatch.setitem(c.ASSETS,repo,dict(revision="abcd",files={"weights":[3,hashlib.sha256(b"abc").hexdigest()]}))
    (root/"refs").mkdir(parents=True)
    (root/"refs/main").write_text("abcd")
    file = root / "snapshots/abcd/weights"
    file.parent.mkdir(parents=True)
    file.write_bytes(b"abc")
    (tmp_path/".verified").write_text(c.fingerprint("opf"))
    assert c.ready(tmp_path,"opf",verify=True)
    file.write_bytes(b"bad")
    assert not c.ready(tmp_path,"opf",verify=True)


@pytest.mark.parametrize("failure",["partial","missing_python","corrupt","broken_package","healthy"])
def test_existing_install_rechecks_offline(confide_home,monkeypatch,failure):
    root = Path(install.envs_dir())/"presidio"
    (root/"bin").mkdir(parents=True)
    if failure != "partial":
        (root/".verified").write_text(c.fingerprint("presidio"))
    if failure != "missing_python":
        (root/"bin/python").touch()
    if failure == "corrupt":
        monkeypatch.setattr(c,"ready",lambda *a,verify=False:not verify)
    calls=[]
    def probe(*args):
        calls.append(True)
        if failure=="broken_package":
            raise ValueError("missing")
    monkeypatch.setattr(c,"probe",probe)
    monkeypatch.setattr(install,"stream",lambda *a,**kw:pytest.fail("unexpected download"))
    if failure=="healthy":
        install.install_layer("presidio")
        assert calls
    else:
        with pytest.raises(install.InstallError,match="Remove it in Settings"):
            install.install_layer("presidio")
        assert root.is_dir()


def test_missing_or_invalid_import_never_selects_default_tag(tmp_path,monkeypatch):
    e=install.engine
    monkeypatch.setattr(e,"DATA",str(tmp_path))
    with pytest.raises(RuntimeError):
        e.local_ollama_settings({})
    assert e.local_ollama_settings({"ollama_model":"qwen2.5:3b"})[1]=="qwen2.5:3b"
    (tmp_path/"models").mkdir()
    receipt=tmp_path/"models/ollama-qwen.name"
    receipt.write_text("broken")
    with pytest.raises(RuntimeError):
        e.local_ollama_settings({})
    receipt.write_text("confide-qwen25:"+"a"*20)
    with pytest.raises(RuntimeError):
        e.local_ollama_settings({"ollama_url":"http://localhost:11434"})


def test_status_rejects_linked_marker(tmp_path):
    other = tmp_path / "other"
    other.write_text(c.fingerprint("presidio"))
    (tmp_path / ".verified").symlink_to(other)
    assert not c.ready(tmp_path, "presidio")


@pytest.mark.parametrize("endpoint", ["", None, "http://localhost:11434"])
def test_nondefault_import_endpoint_stops_before_network(monkeypatch,endpoint):
    monkeypatch.setattr(install,"find_tool",lambda _: "/fake/ollama")
    monkeypatch.setattr(install.engine,"http_ok",lambda _:pytest.fail("network"))
    token=f"ollama:{install.QWEN_REVISION}:{install.QWEN_SHA256}"
    with pytest.raises(install.InstallError):
        install.install_llm(dict(llm_engine="ollama",ollama_url=endpoint,qwen_license=token))
