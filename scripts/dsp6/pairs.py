"""Calibrate the S-DSP event clocks against spc_dsp6; run from the repo root after cargo build --release --examples."""
import subprocess, sys, concurrent.futures as cf, re, json, itertools, random
import os
S=os.path.dirname(os.path.abspath(__file__))+'/'
sys.path.insert(0,S)
src=open(S+'descent.py').read()
# reuse names and scoring from descent.py without running it
ns={}
exec(src.split("cur=dict(DEFAULT)")[0].replace("import os",""),ns)
NAMES=ns['NAMES']; score=ns['score']; ROM=ns['ROM']; RANGES=ns['RANGES']
cur=json.load(open(S+'best_timing.json'))
best=score(cur)&ROM
print('start',len(best),flush=True)
# groups of events that plausibly move together: the env/out/mix chain, dir/header/sample, echo chain, global chain
GROUPS=[["env","out"],["voll","volr","mix"],["endx.clear","endx.set"],["outx","envx"],["header","sample.lsb","sample.msb"],["dir.start.lsb","dir.start.msb"],["srcn.start","srcn.loop"],["kon","koff","flg.1f"],["kon.clear","kon"],["pmon","dir","eon","non"],["echo.read.l","echo.read.r"],["echo.write.l","echo.write.r","output"]]
random.seed(7)
def try_cfg(c): return c,score(c)&ROM
for rnd in range(2):
    for g in GROUPS:
        cands=[]
        for d in range(-6,7):
            if d==0: continue
            c=dict(cur)
            ok=True
            for n in g:
                v=cur[n]+d
                if not 0<=v<32: ok=False
                c[n]=v%32
            if ok: cands.append(c)
        with cf.ThreadPoolExecutor(int(sys.argv[1]) if len(sys.argv)>1 else 10) as ex:
            res=list(ex.map(try_cfg,cands))
        bc,bs=max(res,key=lambda x:len(x[1]))
        if len(bs)>len(best):
            print(f'{g}: {[cur[n] for n in g]} -> {[bc[n] for n in g]}  {len(best)} -> {len(bs)} new:{sorted(bs-best)} lost:{sorted(best-bs)}',flush=True)
            cur=bc; best=bs
            json.dump(cur,open(S+'best_timing2.json','w'))
print('final',len(best),flush=True)
