"""Calibrate the S-DSP event clocks against spc_dsp6; run from the repo root after cargo build --release --examples."""
import subprocess, sys, concurrent.futures as cf, re, json, os, random
import os
S=os.path.dirname(os.path.abspath(__file__))+'/'
NAMES=["srcn.start","srcn.loop","dir.start.lsb","dir.start.msb","dir.loop.lsb","dir.loop.msb","adsr0.0f","adsr0.70","adsr0.80","pitchl","pitchh","adsr1.1f","adsr1.e0","gain.1f","gain.60","gain.7f","gain.80","header","sample.lsb","sample.msb","flg.80","env","out","voll","volr","mix","endx.clear","endx.set","outx","envx","counter","pmon","dir","eon","non","kon.clear","flg.1f","koff","kon","echo.read.l","echo.read.r","fir","efb","flg.20","edl","esa","echo.write.l","echo.write.r","output"]
DEFAULT={"voice_start":0,"stagger":3,"start_at":2,"watch_from":2}
D=dict(zip(NAMES,[0,0,1,1,1,1,1,1,1,1,2,2,2,2,2,2,2,2,2,2,2,3,4,5,5,5,6,6,7,8,0,27,28,28,28,29,30,30,30,22,23,25,26,28,29,29,29,30,30,30]))
# the default Timing from dsp.rs: fill by reading it via a probe run is overkill; use the same table
DEFAULT.update(D)
RANGES={"start_at":range(1,6),"watch_from":range(0,6),"stagger":range(1,7),"voice_start":range(0,32)}
for n in NAMES: RANGES[n]=range(0,32)
def spec(cfg): return ','.join(f'{k}={v}' for k,v in cfg.items())
def score(cfg):
    out=subprocess.run(['./target/release/examples/dsp6survey','games/tests/higan/blargg-spc-6/spc_dsp6.sfc','9000'],env={'TIMING':spec(cfg),'PATH':'/usr/bin:/bin'},capture_output=True,text=True).stdout
    ok={l[5:].strip() for l in out.splitlines() if l.startswith('ok  ') and '/' in l}
    return ok
d=open('games/tests/higan/blargg-spc-6/spc_dsp6.sfc','rb').read()
ROM={m.group(0).decode() for m in re.finditer(rb'(?:Echo|Envelope|KON|Misc|Order|Random|Timing)/[A-Za-z0-9 /\$>.\-_()\x27]{3,50}',d)}
import os
cur=dict(DEFAULT)
if os.path.exists(S+'best_timing.json'): cur=json.load(open(S+'best_timing.json'))
best=score(cur)&ROM
print('start',len(best),flush=True)
keys=[k for k in RANGES]
random.seed(1)
for rnd in range(3):
    improved=False
    for k in keys:
        cands=[v for v in RANGES[k] if v!=cur[k]]
        def run(v):
            c=dict(cur); c[k]=v
            return v,score(c)&ROM
        with cf.ThreadPoolExecutor(10) as ex:
            res=list(ex.map(run,cands))
        bv,bs=max(res,key=lambda x:len(x[1]))
        if len(bs)>len(best) :
            print(f'round {rnd} {k}: {cur[k]} -> {bv}  {len(best)} -> {len(bs)}  new:{sorted(bs-best)} lost:{sorted(best-bs)}',flush=True)
            cur[k]=bv; best=bs; improved=True
            json.dump(cur,open(S+'best_timing.json','w'))
    if not improved: break
print('final',len(best),json.dumps(cur),flush=True)
