from common import ROOT,run
import shutil
ui=ROOT/"desktop/ui"
dist=ui.parent/"dist"
dist.mkdir(exist_ok=True)
run([shutil.which("tsc") or "tsc","-p",ui])
for name in ("style.css","index.html","mark.svg"):
    shutil.copyfile(ui/name,dist/name)
