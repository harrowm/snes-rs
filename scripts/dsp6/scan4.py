import subprocess, sys, concurrent.futures as cf, itertools, re
# scan4.py "test1|test2" name:lo-hi name:lo-hi ...   (extra fixed: name=v)
tests=sys.argv[1].split('|')
axes=[];fixed=[]
for a in sys.argv[2:]:
    if ':' in a:
        n,r=a.split(':'); lo,hi=r.split('-'); axes.append((n,range(int(lo),int(hi)+1)))
    else: fixed.append(a)
def run(combo):
    spec=','.join(fixed+[f'{n}={v}' for (n,_),v in zip(axes,combo)])
    out=subprocess.run(['./target/release/examples/dsp6survey','games/tests/higan/blargg-spc-6/spc_dsp6.sfc','9000'],env={'TIMING':spec,'PATH':'/usr/bin:/bin'},capture_output=True,text=True).stdout
    ok={l[5:].strip() for l in out.splitlines() if l.startswith('ok  ')}
    return combo,ok
base=None
with cf.ThreadPoolExecutor(10) as ex:
    for combo,ok in ex.map(run,itertools.product(*[r for _,r in axes])):
        hit=[t for t in tests if any(t in o for o in ok)]
        if hit: print(combo,hit,len([o for o in ok if '/' in o]),flush=True)
print('done')
