# Lists an exe's imported DLLs and its delay-loaded ones (tests\release\nomedia.ps1).
import struct,sys
d=open(sys.argv[1],'rb').read()
pe=struct.unpack_from('<I',d,0x3c)[0]
nsec=struct.unpack_from('<H',d,pe+6)[0]; opt=pe+24; osz=struct.unpack_from('<H',d,pe+20)[0]
magic=struct.unpack_from('<H',d,opt)[0]; dd=opt+(112 if magic==0x20b else 96)
secs=[struct.unpack_from('<8sIIII',d,opt+osz+i*40) for i in range(nsec)]
def off(rva):
    for n,vs,va,rs,ro in secs:
        if va<=rva<va+max(vs,rs): return rva-va+ro
imp_rva=struct.unpack_from('<I',d,dd+8)[0]; dl_rva=struct.unpack_from('<I',d,dd+13*8)[0]
def name(rva):
    o=off(rva); return d[o:d.index(b'\0',o)].decode()
o=off(imp_rva); out=[]
while True:
    r=struct.unpack_from('<5I',d,o)
    if r[3]==0: break
    out.append(name(r[3])); o+=20
print("imports:", ", ".join(sorted(out)))
if dl_rva:
    o=off(dl_rva); dl=[]
    while True:
        r=struct.unpack_from('<8I',d,o)
        if r[1]==0: break
        dl.append(name(r[1])); o+=32
    print("delay:", ", ".join(dl))
