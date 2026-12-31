"""Offline proof. All paths below are inside a fresh run except for read-only firmware and tools."""
import tempfile
import argparse, hashlib, json, os, shutil, struct, subprocess, time
from pathlib import Path
from common import ROOT, workspace, build, call, run, require, save, sha

SECTORS=65536
START=2048
def fixture(work, seed):
    ident=hashlib.sha256(seed.encode()).hexdigest()[:20]
    save(work/"seed.json",{"seed":seed,"id":ident})
    efi=work/"bootx64.efi"
    run(["rustc","--edition=2021","--target","x86_64-unknown-uefi","-C","opt-level=s",
         "-C","panic=abort","-C","strip=debuginfo","-C","link-arg=/debug:none","-C","link-arg=/timestamp:0", ROOT/"fixtures/boot.rs","-o",efi],
         env={**os.environ,"FIXTURE_ID":ident})
    # FAT16, 2 sectors/cluster, 2 FATs of 128 sectors and 512 root entries.
    app=efi.read_bytes()
    require(0<len(app)<1024*256 and app[:2]==b"MZ","invalid EFI build")
    raw=work/"reference.img"
    def entry(label,cl,sz=0):
        b=bytearray(32)
        b[:11]=label.encode()
        b[11]=32 if sz else 16
        struct.pack_into("<HI",b,26,cl,sz)
        return b
    with raw.open("xb") as f:
        f.truncate(SECTORS*512)
        def put(lba,data):
            f.seek(lba*512)
            f.write(data)
        mbr=bytearray(512)
        mbr[440:444]=bytes.fromhex(ident[:8])
        struct.pack_into("<B3sB3sII",mbr,446,0x80,b"\x20\x21\x00",0xef,b"\xfe\xff\xff",START,SECTORS-START)
        mbr[510:]=b"\x55\xaa"
        put(0,mbr)
        bpb=bytearray(512)
        struct.pack_into("<3s8sHBHBHHBHHHII",bpb,0,b"\xeb\x3c\x90",b"bitPour ",512,2,1,2,512,SECTORS-START,248,128,63,255,START,0)
        struct.pack_into("<BBBI11s8s",bpb,36,128,0,41,int(ident[:8],16),b"NO NAME    ",b"FAT16   ")
        bpb[-2:]=b"\x55\xaa"
        put(START,bpb)
        count=(len(app)+1023)//1024
        fat=[65528,65535,65535,65535,*range(5,4+count),65535]
        for offset in (1,129):
            put(START+offset,struct.pack("<"+"H"*len(fat),*fat))
        put(START+257,entry("EFI        ",2))
        parent=lambda n,p:entry(".          ",n)+entry("..         ",p)
        put(START+289,parent(2,0)+entry("BOOT       ",3))
        put(START+291,parent(3,2)+entry("BOOTX64 EFI",4,len(app)))
        put(START+293,app)
    return raw,ident

def boot(work,output,ident):
    ovmf=Path(os.environ.get("OVMF_DIR","/usr/share/OVMF"))
    code=ovmf/"OVMF_CODE_4M.fd"
    variables=work/"vars.fd"
    shutil.copyfile(ovmf/"OVMF_VARS_4M.fd",variables)
    marker=("BITPOUR_BOOT_OK "+ident).encode()
    serial=work/"serial.log"
    serial.touch(exist_ok=False)
    args=["qemu-system-x86_64","-nodefaults","-machine","q35,accel=tcg","-m","256","-display","none",
          "-no-reboot","-nic","none","-monitor","none","-serial","file:serial.log",
          "-drive",f"if=pflash,unit=0,format=raw,readonly=on,file={code.absolute()}",
          "-drive","if=pflash,unit=1,format=raw,file=vars.fd","-device","qemu-xhci",
          "-drive",f"if=none,id=media,format=raw,readonly=on,file={output.relative_to(work).as_posix()}",
          "-device","usb-storage,drive=media,bootindex=1"]
    with (work/"qemu.log").open("xb") as log,subprocess.Popen(args,cwd=work,stdout=log,stderr=log) as p:
        try:
            until=time.monotonic()+65
            while p.poll() is None and time.monotonic()<until:
                if marker in serial.read_bytes().splitlines():
                    return
                time.sleep(.2)
            raise RuntimeError("No exact serial marker within timeout. See qemu.log and serial.log.")
        finally:
            if p.poll() is None:
                p.terminate()
                try:p.wait(4)
                except subprocess.TimeoutExpired:p.kill()

def main():
    parser=argparse.ArgumentParser()
    parser.add_argument("--file-only",action="store_true")
    parser.add_argument("--seed",default="SpillersTech/bitPour/offline/01")
    opts=parser.parse_args()
    w=workspace("proof")
    print("Evidence",w,flush=True)
    cli=build("bitpour",release=True)/"bitpour"
    result={"boot_witnessed":False,"errors":[]}
    def verdict(label,detail):
        result[label]=detail
        print("PASS",label,detail,flush=True)
    def attempt(label,fn):
        try:return fn()
        except Exception as e:
            result["errors"].append(f"{label} {e}")
            print("FAIL",label,e,flush=True)
    def reproducible():
        first=fixture(w,opts.seed)
        with tempfile.TemporaryDirectory(dir=w) as tmp:
            duplicate=fixture(Path(tmp),opts.seed)
            require(sha(first[0])==sha(duplicate[0]),"identical seed produced different reference disks")
        verdict("deterministic",True)
        return first
    made=attempt("EFI fixture",reproducible)
    if made:
        raw,ident=made
        verdict("reference",sha(raw))
    else:
        raw=w/"flat.img"
        with raw.open("xb") as f:f.truncate(SECTORS*512)
        ident=None
    def restore(image,flags):
        p=call(cli,w,"plan",image,*flags)
        s=p["source"]
        print(f"{s['format']} · container {s['container']} · logical {s['logical']} · capacity {p['capacity']} · range {p['range']}")
        r=call(cli,w,"write",image,"--test-disk",*flags)
        out=w/r["operation_id"]/"disk.img"
        require(r["plan"]==p and r["write_complete"] and r["read_back_verified"],"receipt disagreement")
        require(sha(raw)==sha(out)==r["target_sha256"],"independent full comparison failed")
        verdict(s["format"],{"output":str(out.relative_to(w)),"sha256":sha(out)})
        return out
    plain=attempt("raw",lambda:restore(raw,["--raw"]))
    vmdk=w/"export.vmdk"
    def sparse():
        run(["qemu-img","convert","-f","raw","-O","vmdk","-o","subformat=monolithicSparse",raw,vmdk])
        info=call(cli,w,"inspect",vmdk)
        hole=info["hole"]
        require(hole is not None,"no sparse grain")
        with vmdk.open("rb") as f:
            f.seek(56)
            gd=int.from_bytes(f.read(8),"little")
            index=hole//65536
            f.seek(gd*512+4*(index//512))
            table=int.from_bytes(f.read(4),"little")
            f.seek(table*512+4*(index%512))
            require(f.read(4)==bytes(4),"grain actually allocated")
        output=restore(vmdk,[])
        with output.open("rb") as f:
            f.seek(hole)
            require(f.read(65536)==bytes(65536),"stale sparse bytes")
        verdict("hole",f"0xA5 → zero at {hole}, 65536 bytes")
        return output
    disk=attempt("VMDK",sparse)
    if not opts.file_only and disk and ident:
        def witness():
            boot(w,disk,ident)
            verdict("boot_witnessed",True)
            result["boot_receipt"]={"marker":"BITPOUR_BOOT_OK "+ident,"disk_sha256":sha(disk),"operation":disk.parent.name}
        attempt("USB boot",witness)
    else:print("UNTESTED USB boot")
    source,flags=(vmdk,[]) if disk else (raw,["--raw"])
    def corrupt():
        copy=w/"changed.img"
        shutil.copyfile(disk or plain or raw,copy)
        with copy.open("r+b") as f:
            f.seek(1200000)
            x=f.read(1)[0]
            f.seek(-1,1)
            f.write(bytes([x^1]))
        r=call(cli,w,"verify",source,copy,*flags,code=3)
        require(r["failed_range"]==[1200000,1200001] and r["outcome"]=="Failed" and not r["read_back_verified"],"false verification")
        verdict("mismatch",r["operation_id"])
    def refusal():
        size=raw.stat().st_size-512
        test=w/"short.img"
        with test.open("xb") as f:f.write(b"\xa5"*size)
        before=sha(test)
        r=call(cli,w,"write",source,*flags,"--capacity",size,"--test-disk",code=2)
        require(r["outcome"]=="Refused" and r["written"]==0 and not (w/r["operation_id"]/"disk.img").exists(),"write was allowed")
        check=call(cli,w,"verify",source,test,*flags,code=2)
        require(check["outcome"]=="Refused" and sha(test)==before,"short file changed")
        verdict("refusal",r["operation_id"])
    attempt("mismatch",corrupt)
    attempt("one sector short",refusal)
    save(w/"evidence.json",result)
    if result["errors"] or (not opts.file_only and not result["boot_witnessed"]):
        raise SystemExit("PARTIAL proof")
    print("File checks complete" if opts.file_only else "USB guest proof complete")
if __name__=="__main__":main()
