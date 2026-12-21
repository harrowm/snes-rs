import zlib,struct,sys
def f(b):
    c=(zlib.crc32(b)&0xffffffff)^0xffffffff
    return struct.unpack('<I',struct.pack('>I',c))[0]
T=int(sys.argv[1],16); N=int(sys.argv[2],16); BASE=int(sys.argv[3],16); FLIP=int(sys.argv[4],16)
base=bytearray()
for v in range(8):
    base.append(v); base+=bytes([BASE])*N
fb=f(bytes(base)); D={}
for v in range(8):
    for a in range(N):
        m=bytearray(base); m[v*(N+1)+1+a]=FLIP
        D[(v,a)]=f(bytes(m))^fb
want=T^fb
for k in range(-6,7):
    W={}
    for c in range(-30,70):
        for w in range(1,13):
            x=0
            for v in range(8):
                for j in range(w):
                    a=c+k*v+j
                    if 0<=a<N: x^=D[(v,a)]
            W[(c,w)]=x
    items=list(W.items())
    byval={}
    for key,x in items: byval.setdefault(x,[]).append(key)
    hit=[]
    if want in byval: hit.append(('1',byval[want][:3]))
    pair={}
    for i,(k1,x1) in enumerate(items):
        for k2,x2 in items[i+1:]:
            pair.setdefault(x1^x2,(k1,k2))
    if want in pair: hit.append(('2',pair[want]))
    for k3,x3 in items:
        r=x3^want
        if r in pair: hit.append(('3',pair[r],k3)); break
    if hit: print(k,hit)
print('done')
