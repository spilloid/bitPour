"""Boot only the freshly built test disk. Capture the display for manual review.
Never report success from a screenshot or exit code alone. No VM installation,
host disk, firmware customization, network or physical device is involved.
"""
from pathlib import Path
import argparse,hashlib,json,shutil,socket,subprocess,tempfile,time

parser=argparse.ArgumentParser()
parser.add_argument("run",type=Path)
parser.add_argument("--scratch-disk",action="store_true",help="Attach a newly created blank 70 GiB guest disk for WinPE checks")
opts=parser.parse_args()
run=opts.run.resolve(strict=True)
receipt=json.loads((run/"receipt.json").read_text())
if not (run.name==receipt["operation_id"] and run.name.startswith("bp-")):raise ValueError("Wrong job")
if receipt["operation"]!="Construct Windows Setup" or not receipt["read_back_verified"]:raise ValueError("Unverified job")
img=run/"setup.img"
if not img.is_file() or img.is_symlink() or img.stat().st_size!=receipt["capacity"]:raise ValueError("Wrong image")
with img.open("rb") as f:
    if hashlib.file_digest(f,"sha256").hexdigest()!=receipt["image_sha256"]:
        raise ValueError("Image changed")
if "," in str(img):
    raise ValueError("Unsupported QEMU path")
work=Path(tempfile.mkdtemp(prefix="boot-",dir=run))
print("VM evidence",work,flush=True)
firmware=Path("/usr/share/OVMF")
shutil.copyfile(firmware/"OVMF_VARS_4M.fd",work/"vars.fd")
args=["qemu-system-x86_64","-machine","q35,accel=tcg","-cpu","Haswell-noTSX","-smp","2",
      "-m","2304","-nodefaults","-no-reboot","-display","none","-nic","none",
      "-device","bochs-display","-device","qemu-xhci","-device","usb-kbd","-device","usb-tablet",
      "-drive",f"if=pflash,unit=0,readonly=on,format=raw,file={firmware}/OVMF_CODE_4M.fd",
      "-drive","if=pflash,unit=1,format=raw,file=vars.fd",
      "-drive",f"file={img},format=raw,if=none,id=installer,snapshot=on",
      "-device","usb-storage,drive=installer,removable=true,bootindex=1","-boot","strict=on",
      "-monitor","unix:hmp,server=on,wait=off"]
if opts.scratch_disk:
    if shutil.disk_usage(work).free<90*1024**3:raise RuntimeError("Need space for private disposable VM storage")
    subprocess.run(["qemu-img","create","-f","qcow2","blank.qcow2","70G"],cwd=work,check=True)
    args.extend(["-drive","if=none,id=dest,format=qcow2,file=blank.qcow2","-device","ide-hd,bus=ide.0,drive=dest"])
with (work/"qemu.log").open("wb") as log,subprocess.Popen(args,cwd=work,stdout=log,stderr=log) as proc:
    try:
        for tick in range(60):
            if proc.poll() is not None:raise RuntimeError("VM exited, inspect qemu.log")
            if (work/"hmp").exists():break
            time.sleep(.25)
        with socket.socket(socket.AF_UNIX,socket.SOCK_STREAM) as mon:
            mon.connect(str(work/"hmp"))
            mon.settimeout(3)
            def command(msg):
                mon.sendall((msg+"\n").encode())
                data=b""
                while not data.endswith(b"(qemu) "):
                    buf=mon.recv(8192)
                    if not buf:raise RuntimeError("Monitor closed")
                    data+=buf
            mon.recv(8192)
            for t in range(1,61):
                time.sleep(10)
                if (work/"stop").exists():break
                command("screendump screen.ppm")
                subprocess.run(["convert","screen.ppm","-resize","880x660>",f"screen-{t:02d}.png"],cwd=work,check=True)
                print("Captured",t,flush=True)
    finally:
        proc.terminate()
        try:proc.wait(timeout=12)
        except subprocess.TimeoutExpired:proc.kill();proc.wait()
