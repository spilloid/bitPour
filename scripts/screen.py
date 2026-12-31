"""Linux desktop harness. Use a dedicated Xvfb DISPLAY. Only touches fresh XDG_DATA_HOME."""
import os,time,subprocess,sys,signal,json,threading
from pathlib import Path
from common import workspace,run,require,save
w=workspace("desktop")
home=w/"data"
home.mkdir()
runs=home/"tech.spillers.bitpour/runs"
print("UI evidence",w,flush=True)
def x(*a):
    return subprocess.check_output(["xdotool",*map(str,a)],stderr=subprocess.DEVNULL).decode().strip()
def click(a,b):
    x("mousemove","--window",window,a,b,"click",1)
def capture(name):
    run(["import","-window",window,w/(name+".png")])
def wait_for(fn,timeout=15):
    end=time.monotonic()+timeout
    while time.monotonic()<end:
        value=fn()
        if value:return value
        time.sleep(.02)
    raise RuntimeError("Desktop wait expired")
def find():
    try:return x("search","--onlyvisible","--name","^bitPour$").splitlines()[-1]
    except (subprocess.CalledProcessError,IndexError):return None

def usage():
    tree={p.pid}
    breakdown={}
    total=0
    rss=0
    for row in sorted(Path("/proc").glob("[0-9]*"),key=lambda x:int(x.name)):
        try:
            info=(row/"status").read_text()
            if int(info.split("PPid:")[1].split()[0]) in tree:tree.add(int(row.name))
            if int(row.name) in tree:
                amount=int((row/"smaps_rollup").read_text().split("Pss:")[1].split()[0])
                total+=amount
                breakdown[row.name+" "+(row/"comm").read_text().strip()]=round(amount/1024,1)
                rss+=int(info.split("VmRSS:")[1].split()[0])
        except (OSError,IndexError,ValueError): pass
    if not samples and total:save(w/"processes.json",breakdown)
    return [round(total/1024,1),round(rss/1024,1)]
def sample_usage():
    while p.poll() is None:
        samples.append(usage());time.sleep(.1)
samples=[]
start=time.monotonic()
env={**os.environ,"XDG_DATA_HOME":str(home)}
with (w/"app.log").open("wb") as log,subprocess.Popen([sys.argv[1]],env=env,stdout=log,stderr=log) as p:
    try:
        window=wait_for(find)
        print("Window",window,x("getwindowgeometry",window),flush=True)
        x("windowfocus",window)
        visible=time.monotonic()-start
        time.sleep(1.5)
        idle=usage()
        threading.Thread(target=sample_usage,daemon=True).start()
        capture("empty")
        click(755,34)
        time.sleep(4)
        capture("ready")
        if "--probe" in sys.argv:sys.exit()
        click(540,293)
        x("key","Down","Return")
        time.sleep(3)
        capture("blocked")
        click(755,34)
        time.sleep(3)
        def exercise(inject):
            existing=set(runs.glob("*/disk.img"))
            click(746,480)
            disk=wait_for(lambda:next(iter(set(runs.glob("*/disk.img"))-existing),None))
            def writing_now():
                with disk.open("rb") as f:return f.read(7)==b"bitPour"
            wait_for(writing_now)
            if inject:
                with disk.open("r+b") as f:
                    f.seek(87)
                    f.write(b"!")
            else:
                capture("writing")
            path=disk.parent/"receipt.json"
            wait_for(path.exists,40)
            time.sleep(.6)
            capture("failed" if inject else "verified")
            receipt=json.loads(path.read_text())
            print(receipt["outcome"],receipt["failed_range"],flush=True)
            require(receipt["read_back_verified"]!=inject,"wrong read-back verdict")
            if inject:require(receipt["failed_range"]==[87,88],"wrong damaged byte")
        exercise(False)
        click(755,34)
        time.sleep(3)
        exercise(True)
        save(w/"footprint.json",{"first_visible_s":visible,"idle_PSS_RSS_MiB":idle,"peak_PSS_RSS_MiB":list(map(max,zip(*samples)))})
    finally:
        p.terminate()
        try:p.wait(3)
        except subprocess.TimeoutExpired:p.kill()
