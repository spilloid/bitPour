"""Linux integration checks using only generated data."""
import hashlib, os, shutil, json, sys, subprocess, time
from pathlib import Path
from common import build,workspace,run,require,sha,call,save
cli=build("bitpour",release=True)/"bitpour"
w=workspace("checks")
print("Test evidence",w,flush=True)
def refuse(path,raw=True):
    before=set(w.glob("bp-*"))
    call(cli,w,"write",path,"--test-disk",*(["--raw"] if raw else []),code=2)
    require(before==set(w.glob("bp-*")),"invalid input opened a target")
def formats():
    tree=w/"linux"
    tree.mkdir()
    for path in ["/usr/lib/ISOLINUX/isolinux.bin","/usr/lib/syslinux/modules/bios/ldlinux.c32"]:
        shutil.copy(path,tree)
    hybrid=w/"renamed.img"
    run(["xorriso","-as","mkisofs","-quiet","-o",hybrid,"-isohybrid-mbr","/usr/lib/ISOLINUX/isohdpfx.bin",
        "-b","isolinux.bin","-c","boot.cat","-no-emul-boot","-boot-load-size","4","-boot-info-table",tree])
    r=call(cli,w,"write",hybrid,"--test-disk")
    require(r["plan"]["source"]["format"]=="Hybrid ISO" and sha(hybrid)==sha(w/r["operation_id"]/"disk.img"),"hybrid")
    bad=w/"optical.img"
    run(["xorriso","-as","mkisofs","-quiet","-o",bad,tree])
    refuse(bad)
    flat=w/"source.img"
    flat.write_bytes(bytes(1048576)+b"a"*1048576)
    refuse(flat,False)
    disk=w/"container.img"
    run(["qemu-img","convert","-f","raw","-O","vmdk",flat,disk])
    original=disk.read_bytes()
    assert call(cli,w,"inspect",disk)["format"]=="VMware sparse"
    cid=original.index(b"CID=")+4
    end=original.index(b"\n",cid)
    for value,valid in [(b"1",True),(b"61d8ef5",True),(b"01234567",True),(b"",False),(b"012345678",False),(b"abcdxyz",False)]:
        descriptor=original[512:512*21].rstrip(b"\0")
        data=descriptor[:cid-512]+value+descriptor[end-512:]
        disk.write_bytes(original[:512]+data.ljust(20*512,b"\0")+original[512*21:])
        if valid:require(call(cli,w,"inspect",disk)["format"]=="VMware sparse","CID compatibility")
        else:refuse(disk)
    for off,value in [(8,b"\xff"),(12,b"\xff"*8),(56,b"\xff"*8),(72,b"\x01"),(77,b"\x01"),
        (original.index(b"ffffffff"),b"12345678"),(original.index(b"container.img"),b"../parent.vmd"),
        (original.index(b"SPARSE"),b"FLAT  "),(int.from_bytes(original[56:64],"little")*512,b"\xff"*4)]:
        disk.write_bytes(original[:off]+value+original[off+len(value):])
        refuse(disk)
    disk.write_bytes(original[:-512])
    refuse(disk)
    print("PASS hybrid, optical-only, VMDK offset, flag, parent, extent and truncation controls")
    req=[{"jsonrpc":"2.0","id":i,"method":"tools/call","params":{"name":method,"arguments":args}}
        for i,(method,args) in enumerate([("plan",{}),("stage",{"approve":True}),("write",{}),("stage",{})])]
    before=set(w.glob("bp-*"))
    out=run([cli,"--runs",w,"mcp",flat,"--raw"],input="\n".join(map(json.dumps,req))+"\n",text=True,capture_output=True)
    replies=list(map(json.loads,out.stdout.splitlines()))
    require(json.loads(replies[0]["result"]["content"][0]["text"])==call(cli,w,"plan",flat,"--raw"),"plan parity")
    require("error" in replies[1] and "error" in replies[2] and "DENIED" in str(replies[3]) and before==set(w.glob("bp-*")),"MCP mutation")
    print("PASS MCP plan parity and self-approval refusal")
    with flat.open("r+b") as f:f.truncate(128*1048576)
    with (w/"interruption.log").open("wb") as log:
        p=subprocess.Popen([cli,"--runs",w,"write",flat,"--raw","--test-disk"],stderr=log,stdout=log)
        try:
            end=time.monotonic()+15
            while time.monotonic()<end:
                new=set(w.glob("bp-*"))-before
                if new and (next(iter(new))/"disk.img").exists():break
                time.sleep(.001)
            require(new and p.poll() is None,"interruption window")
        finally:
            p.kill();p.wait()
    ident=next(iter(new)).name
    require(ident in call(cli,w,"doctor")["interrupted"] and call(cli,w,"receipt",ident)["may_be_incomplete"],"recovery")
    print("PASS killed foreground process and recovered incomplete record")
def installer():
    payload=w/"payload"
    payload.mkdir()
    setup=w/"setup"
    (setup/"efi/boot").mkdir(parents=True)
    (setup/"sources").mkdir()
    for i in range(5):
        (payload/f"content{i}.dat").write_bytes(hashlib.shake_256(bytes([i])).digest(700000))
    (setup/"setup.exe").write_bytes(b"MZ synthetic Setup")
    (setup/"efi/boot/bootx64.efi").write_bytes(b"MZ synthetic UEFI loader")
    run(["wimlib-imagex","capture",payload,setup/"sources/install.wim","fixture","--compress=none","--quiet"])
    shutil.copy(setup/"sources/install.wim",setup/"sources/boot.wim")
    iso=w/"setup.iso"
    run(["xorriso","-as","mkisofs","-quiet","-J","-o",iso,setup])
    refuse(iso)
    udf=w/"setup-udf.iso"
    run(["genisoimage","-quiet","-udf","-J","-o",udf,setup])
    refuse(udf)
    for src in [setup,iso,udf]:
        plan=call(cli,w,"windows-plan",src)
        require(plan["architecture"]=="efi/boot/bootx64.efi","wrong platform")
        r=call(cli,w,"windows-build",src,"--test-disk","--split-mib",1)
        require(call(cli,w,"receipt",r["operation_id"])==r,"constructed receipt parity")
        save(w/(src.name+"-receipt.json"),r)
        image=w/r["operation_id"]/"setup.img"
        back=w/(src.name+"-readback")
        back.mkdir()
        run(["mcopy","-s","-i",str(image)+"@@1048576","::/*",back])
        got={str(p.relative_to(back)).lower():sha(p) for p in back.rglob("*") if p.is_file()}
        require(got==r["manifest"] and len([k for k in got if k.endswith(".swm")])>=2,"FAT manifest")
        require(call(cli,w,"windows-check",r["operation_id"],back)["checked"]==r["written"],"recheck byte count")
        if src==setup:
            mixed=back/"Setup.EXE"
            (back/"setup.exe").rename(mixed)
            require(call(cli,w,"windows-check",r["operation_id"],back)["checked"]==r["written"],"FAT case folding")
            (back/"setup.exe").write_bytes(b"collision")
            require("ambiguous" in call(cli,w,"windows-check",r["operation_id"],back,code=3)["error"],"case collision")
            (back/"setup.exe").unlink()
            mixed.rename(back/"setup.exe")
        dest=w/(src.name+"-applied")
        run(["wimlib-imagex","apply",back/"sources/install.swm","1",dest,"--ref="+str(back/"sources/install*.swm"),"--quiet"])
        require(all(sha(p)==sha(dest/p.name) for p in payload.iterdir()),"applied WIM content")
        print("PASS Windows",src.name,len(got),"files independently read, SWM applied")
        if src==setup:
            # Import a real split payload, like the output of the Media Creation Tool.
            rebuilt=call(cli,w,"windows-build",back,"--test-disk")
            require(rebuilt["plan"]["existing_parts"]>=2,"split WIM detection")
            require(rebuilt["manifest"]==got,"split WIM changed")
            second=back/"sources/install2.swm"
            data=second.read_bytes()
            second.rename(second.with_suffix(".missing"))
            call(cli,w,"windows-plan",back,code=2)
            second.with_suffix(".missing").rename(second)
            second.write_bytes(data[:256])
            check=call(cli,w,"windows-check",r["operation_id"],back,code=3)
            require(check["outcome"]=="Failed" and "install2.swm" in check["error"],"recheck missed damage")
            call(cli,w,"windows-plan",back,code=2)
            for field in [24,40,42]:
                second.write_bytes(data[:field]+bytes([data[field]^1])+data[field+1:])
                call(cli,w,"windows-plan",back,code=2)
            second.write_bytes(data)
            print("PASS pre-split import, missing part, mixed archive, incorrect numbering and count")
def main():
    errors=[]
    for fn in [formats,installer]:
        try:fn()
        except Exception as e:
            import traceback
            traceback.print_exc()
            errors.append(str(e))
    require(not errors,str(errors))
if __name__=="__main__":main()
