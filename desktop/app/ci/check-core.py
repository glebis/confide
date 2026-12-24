"""Clean online test for the bundled interpreter. No document or model is sent."""
from pathlib import Path
import subprocess as sp, sys, os, json, tempfile, shutil
c=Path(sys.argv[1]).resolve()
backend=c/'Resources/app/backend'
py=c/'Resources/python/bin/python3.11'
assert shutil.disk_usage(Path.cwd()).free > 2*2**30
with tempfile.TemporaryDirectory(dir=Path.cwd(),prefix='base-') as home:
    env=dict(HOME=home,CONFIDE_HOME=home+'/data',PATH='/usr/bin:/bin',TMPDIR=home,
             PYTHONSAFEPATH='1',PYTHONNOUSERSITE='1',PYTHONDONTWRITEBYTECODE='1',
             PYTHONPATH=str(backend/'netguard'),CONFIDE_GUARDED='1')
    p=sp.Popen([py,backend/'engine.py','serve'],env=env,cwd='/',text=True,stdin=sp.PIPE,stdout=sp.PIPE)
    def request(op,**kwargs):
        p.stdin.write(json.dumps(dict(id=1,cmd=op,**kwargs))+'\n')
        p.stdin.flush()
        for line in p.stdout:
            row=json.loads(line)
            if row.get('event')=='log' and any(w in row['line'] for w in ['ERROR','Error:','failed']): print(row['line'][:180],flush=True)
            if row.get('event')=='done' or 'error' in row:return row
        raise RuntimeError('engine stopped')
    try:
        assert json.loads(p.stdout.readline())['event']=='ready'
        for layer in ['pdf','regex','natasha','presidio']:
            res=request('install',layer=layer,settings={})
            print(layer,res,flush=True)
            assert res.get('ok')
        for lang,text,needed in [('ru','Мария Иванова из Казани. mira@example.com',{'regex','natasha'}),
                                ('en','Pat Example met Jane Smith. pat@example.invalid',{'regex','presidio'})]:
            res=request('detect',text=text,lang=lang,mode='maximum')
            print(lang,res.get('layers'),res.get('skipped'),flush=True)
            assert needed.issubset(res['layers'])
    finally:
        p.stdin.close()
        p.wait(timeout=20)
