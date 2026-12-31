import hashlib, json, os, subprocess, tempfile, sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]

def run(args, **kw):
    return subprocess.run([str(x) for x in args], check=True, **kw)

def build(*packages, release=False):
    run(["cargo", "build", "--offline", "--locked", *(["--release"] if release else []),
         *(x for pkg in packages for x in ["-p",pkg])])
    target = json.loads(subprocess.check_output(["cargo","metadata","--locked","--offline","--format-version=1","--no-deps"]))["target_directory"]
    return Path(target) / ("release" if release else "debug")

def workspace(label):
    runs = ROOT / "runs"
    runs.mkdir(exist_ok=True)
    return Path(tempfile.mkdtemp(prefix=label+"-",dir=runs))

def sha(path):
    with path.open("rb") as f:
        h=hashlib.sha256()
        for data in iter(lambda:f.read(1024*1024),b""):
            h.update(data)
        return h.hexdigest()

def call(cli, work, *args, code=0):
    with (work/"progress.log").open("ab") as log:
        p=subprocess.run([str(cli),"--runs",str(work),*map(str,args)], stdout=subprocess.PIPE,stderr=log)
    if p.returncode!=code:
        raise RuntimeError(f"{args[0]} exited {p.returncode}, expected {code}: {p.stdout[:500]}")
    return json.loads(p.stdout)

def require(ok, message):
    if not ok:
        raise RuntimeError(message)

def save(path,data):
    path.write_text(json.dumps(data,indent=2)+"\n",encoding="utf-8")
