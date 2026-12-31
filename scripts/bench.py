"""Two sizes on the same filesystem. Buffered, single foreground job, final fsync."""
from common import workspace,build,run,require,sha,call,save
import time,platform,os,subprocess
w=workspace("bench")
cli=build("bitpour",release=True)/"bitpour"
print("Benchmarks",w)
results=[]
def measure(command):
    start=time.perf_counter()
    run(command,stdout=subprocess.DEVNULL)
    return time.perf_counter()-start
for mb in (32,256):
    source=w/f"source-{mb}.img"
    out=w/f"baseline-{mb}.img"
    with source.open("xb") as f,out.open("xb") as g:
        for n in range(mb):
            f.write(bytes([1+n%250])*1048576)
            g.write(bytes([165])*1048576)
    setup=["dd","bs=1M","status=none","conv=notrunc,fsync",f"of={out}",f"if={source}"]
    base_write=measure(setup)
    with out.open("rb") as stream:
        os.posix_fadvise(stream.fileno(),0,0,os.POSIX_FADV_DONTNEED)
    base_verify=measure(["cmp",source,out])
    start=time.perf_counter()
    result=call(cli,w,"write",source,"--test-disk","--raw")
    total=time.perf_counter()-start
    require(result["target_sha256"]==sha(out) and result["read_back_verified"],"bench mismatch")
    results.append({"MiB":mb,"engine_write_MiBs":round(mb*1000/result["write_ms"],1),
      "engine_verify_MiBs":round(mb*1000/result["verify_ms"],1),"wall_s":round(total,3),
      "dd_fsync_MiBs":round(mb/base_write,1),"cmp_MiBs":round(mb/base_verify,1)})
    print(results[-1])
save(w/"results.json",{"system":platform.system(),"arch":platform.machine(),"results":results})
