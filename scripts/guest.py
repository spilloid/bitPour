"""Two fresh USB targets in an isolated Linux initramfs, with a hot-swap control."""
import os, subprocess, time, shutil, hashlib, json
from pathlib import Path
from common import run,workspace,sha,require,save
work=workspace("guest")
print("Linux guest evidence",work,flush=True)
target="x86_64-unknown-linux-musl"
run(["cargo","build","--locked","--offline","--release","--example","ram_guest","-p","bitpour-engine","--target",target],env={**os.environ,"RUSTFLAGS":""})
out=Path(json.loads(subprocess.check_output(["cargo","metadata","--offline","--locked","--no-deps","--format-version=1"]))["target_directory"])
version=os.environ.get("BP_KERNEL") or next(Path("/lib/modules").iterdir()).name
tree=work/"ram"
for name in ["proc","sys","dev","bin","tmp"]:
    (tree/name).mkdir(parents=True)
shutil.copyfile(out/target/"release/examples/ram_guest",tree/"adapter")
(tree/"adapter").chmod(0o755)
shutil.copy("/bin/busybox",tree/"bin/busybox")
modules={}
for name in ["xhci-pci","usb-storage","sd_mod"]:
    text=subprocess.check_output(["modprobe","-S",version,"-D",name],text=True)
    for line in text.splitlines():
        if not line.startswith("insmod "):continue
        src=Path(line.split()[1])
        if src in modules:continue
        dest=tree/f"{len(modules)}.ko"
        require(src.suffix==".ko","Use uncompressed Debian guest modules")
        shutil.copyfile(src,dest)
        modules[src]=dest.name
reference=tree/"original.img"
reference.write_bytes(hashlib.shake_256(b"bitPour guest usb reference 1").digest(4*1024*1024))
init=tree/"init"
init.write_text("""#!/bin/busybox sh
export PATH=/bin
/bin/busybox --install -s /bin
mount -t proc proc /proc
mount -t sysfs sysfs /sys
mount -t devtmpfs devtmpfs /dev
"""+"".join("insmod /"+v+"\n" for v in modules.values())+"""
sleep 4
cat /proc/partitions
cat /proc/self/mountinfo
ls -l /proc/[0-9]*/ns/mnt | head -8
/adapter
echo BP_DONE
poweroff -f
""")
init.chmod(0o755)
with (work/"ram.cpio").open("xb") as cpio:
    run(["cpio","-o","-H","newc"],cwd=tree,input="\n".join(str(p.relative_to(tree)) for p in tree.rglob("*"))+"\n",text=True,stdout=cpio)
def attempt(label,swap):
    d=work/label
    d.mkdir()
    args=["qemu-system-x86_64","-machine","q35,accel=tcg","-m","384","-no-reboot","-nodefaults","-nic","none","-display","none",
          "-monitor","stdio","-serial","file:guest.log","-smbios","type=1,product=bitPour disposable fixture",
          "-kernel",f"/boot/vmlinuz-{version}","-initrd","../ram.cpio","-append","console=ttyS0 panic=-1 quiet rdinit=/init",
          "-device","qemu-xhci,id=controller"]
    original={}
    for i,name in enumerate(["approved","decoy"]+(["replacement"] if swap else [])):
        image=d/(name+".img")
        image.write_bytes(bytes([0xa5+i])*reference.stat().st_size)
        original[name]=sha(image)
        args+=["-drive",f"file={name}.img,format=raw,id={name},if=none,cache=writeback"]
        if i<2:args+=["-device",f"usb-storage,id=usb{i},bus=controller.0,port={i+1},drive={name},serial=fixture-{name}"]
    with (d/"monitor.log").open("wb") as log,subprocess.Popen(args,cwd=d,stdin=subprocess.PIPE,stdout=log,stderr=log) as p:
        try:
            until=time.monotonic()+100
            switched=False
            while p.poll() is None and time.monotonic()<until:
                time.sleep(.1)
                if swap and not switched and (d/"guest.log").exists() and b"BP_STAGED" in (d/"guest.log").read_bytes():
                    p.stdin.write(b"device_del usb0\n");p.stdin.flush()
                    time.sleep(.6)
                    p.stdin.write(b"device_add usb-storage,id=usb2,bus=controller.0,port=1,drive=replacement,serial=fixture-approved\n")
                    p.stdin.flush()
                    switched=True
            require(p.poll()==0,"Guest did not shut down cleanly")
        finally:
            if p.poll() is None:p.kill()
    after={k:sha(d/(k+".img")) for k in original}
    log=(d/"guest.log").read_text(errors="replace")
    print(log[-450:],flush=True)
    save(d/"hashes.json",{"before":original,"after":after,"reference":sha(reference)})
    require("BP_STAGED" in log and "BP_DONE" in log,"Guest never reviewed both disks")
    if swap:
        require(switched and "BP_REFUSED REPLACED" in log and after==original,"Substitution was not rejected")
    else:
        require("BP_VERIFIED "+sha(reference) in log and after["approved"]==sha(reference) and original["decoy"]==after["decoy"],"Decoy or output hash mismatch")
    print("PASS",label)
attempt("restore",False)
attempt("swap",True)
