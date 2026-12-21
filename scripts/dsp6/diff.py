import subprocess,sys,re
spec=sys.argv[1]
base=sys.argv[2] if len(sys.argv)>2 else '/tmp/dsp6_base.txt'
out=subprocess.run(['./target/release/examples/dsp6survey','games/tests/higan/blargg-spc-6/spc_dsp6.sfc','9000'],env={'TIMING':spec,'PATH':'/usr/bin:/bin'},capture_output=True,text=True).stdout
open('/tmp/dsp6_last.txt','w').write(out)
d=open('./games/tests/higan/blargg-spc-6/spc_dsp6.sfc','rb').read()
rom=sorted({m.group(0).decode() for m in re.finditer(rb'(?:Echo|Envelope|KON|Misc|Order|Random|Timing)/[A-Za-z0-9 /\$>.\-_()\x27]{3,50}',d)})
ok=lambda t:{l[5:].strip() for l in t.splitlines() if l.startswith('ok  ')}
a=ok(open(base).read()); b=ok(out)
print('pass',sum(t in b for t in rom),'of',len(rom))
print('newly pass',[t for t in rom if t in b and t not in a])
print('newly fail',[t for t in rom if t not in b and t in a])
