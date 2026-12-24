"""Explicit online opt-in for uncached component installs; offline probes use fictional text only."""
from pathlib import Path
import subprocess as sp
import os,sys,tempfile,shutil,time
if len(sys.argv)<3 or not set(sys.argv[2:]) <= {"gliner","philter","opf"}:
    sys.exit("usage: check-components.py Contents philter gliner opf")
contents=Path(sys.argv[1]).resolve()
backend=contents/'Resources/app/backend'
py=contents/'Resources/python/bin/python3.11'
for layer in sys.argv[2:]:
    free=shutil.disk_usage(Path.cwd()).free/2**30
    if free < {'opf':5.5,'gliner':4,'philter':2}[layer]:
        sys.exit('Insufficient free space for '+layer)
    with tempfile.TemporaryDirectory(dir=Path.cwd(),prefix='disposable-') as tmp:
        home=Path(tmp)
        env=dict(HOME=tmp,CONFIDE_HOME=tmp+'/data',PATH='/usr/bin:/bin',TMPDIR=tmp,
                 PYTHONSAFEPATH='1',PYTHONNOUSERSITE='1',PYTHONDONTWRITEBYTECODE='1',
                 PIP_NO_CACHE_DIR='1',PIP_DISABLE_PIP_VERSION_CHECK='1')
        start=time.monotonic()
        print(layer,'fresh install',round(free,1),'GiB free',flush=True)
        r=sp.run([py,backend/'install.py',layer,'{}'],cwd='/',env=env,stdout=sp.PIPE,
                 stderr=sp.STDOUT,text=True,timeout=900)
        if r.returncode:
            print('\n'.join(l[:180] for l in r.stdout.splitlines() if 'ERROR' in l or 'failed' in l or 'not pass' in l)[-1200:])
            print(r.stdout[-480:])
            sys.exit(1)
        guard=dict(env,PYTHONPATH=str(backend/'netguard'),CONFIDE_GUARDED='1')
        code="""import sys
sys.path.insert(0,sys.argv[1])
import engine
layer=sys.argv[2]
assert engine.guard_active() and engine.layer_ready(layer,{})
events=[]
engine.send=events.append
try:
 engine.cmd_detect(dict(id=1,lang="en",mode="maximum",text="Pat Example met Jane Smith in Seattle. pat@example.invalid"))
 done=events[-1]
 assert layer in done["layers"], done.get("skipped")
 spans=[e["spans"] for e in events if e.get("event")=="spans"][-1]
 labels={s[2] for s in spans if layer in s[3].split("+")}
 print("Maximum mode labels",sorted(labels))
 assert labels
 if layer in ("gliner","opf"):assert {"PERSON","EMAIL"} <= labels
finally:
 for w in engine._WORKERS.values():
  w.p.kill()
  w.p.wait()
"""
        sp.run([py,'-c',code,backend,layer],env=guard,cwd='/',check=True,timeout=300)
        print(layer,'passed in',round(time.monotonic()-start),'seconds',
              sum(p.stat().st_size for p in home.rglob('*') if p.is_file() and not p.is_symlink()),'bytes',flush=True)
