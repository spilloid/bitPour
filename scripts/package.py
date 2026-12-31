"""No network, installation, code signing or publishing."""
import json, os, shutil, platform, sys, subprocess, tarfile, zipfile, plistlib
from common import ROOT,build,sha,run,require,save,workspace
from pathlib import Path
run([sys.executable,ROOT/"scripts/ui.py"])
cross="--windows-cross" in sys.argv
if cross:
    target="x86_64-pc-windows-gnu"
    run(["cargo","build","--release","--locked","--offline","-p","bitpour","-p","bitpour-desktop","--target",target])
    out=Path(json.loads(subprocess.check_output(["cargo","metadata","--offline","--locked","--no-deps","--format-version=1"]))["target_directory"])/target/"release"
else:
    out=build("bitpour","bitpour-desktop",release=True)
metadata=json.loads(subprocess.check_output(["cargo","metadata","--locked","--offline","--no-deps","--format-version=1"]))
versions={p["version"] for p in metadata["packages"] if p["id"] in metadata["workspace_members"]}
require(len(versions)==1,"Workspace versions disagree")
version=versions.pop()
require(json.loads((ROOT/"desktop/tauri.conf.json").read_text())["version"]==version,"Tauri version mismatch")
require(f'<span class="build">{version}</span>' in (ROOT/"desktop/dist/index.html").read_text(encoding="utf-8"),"Desktop version mismatch")
system="Windows" if cross else platform.system()
machine=platform.machine().lower()
if not cross:target=subprocess.check_output(["rustc","-vV"],text=True).split("host: ")[1].split()[0]
base=f"bitPour-{version}-{system}-{machine}"
dist=ROOT/"artifacts"/version/f"{system}-{machine}"
dist.mkdir(exist_ok=True,parents=True)
stage=workspace("package")/base
stage.mkdir()
ext=".exe" if system=="Windows" else ""
cli="bitpour"+ext
app="bitpour-desktop"+ext
for name in (cli,app):shutil.copy(out/name,stage/name)
loader="WebView2Loader.dll"
if system=="Windows":
    # GNU links the loader dynamically. MSVC can use the static import.
    if "gnu" in target:require((out/loader).is_file(),"Missing x64 WebView2 loader")
    if (out/loader).is_file():shutil.copy(out/loader,stage/loader)
shutil.copy(ROOT/"LICENSE",stage)
shutil.copy(ROOT/"README.md",stage)
data=json.loads(subprocess.check_output(["cargo","metadata","--locked","--offline","--format-version=1","--filter-platform",target]))
licenses=stage/"licenses"
licenses.mkdir()
with (stage/"THIRD-PARTY.txt").open("w",encoding="utf-8") as f:
    f.write("bitPour build inventory including optional and build dependencies\n")
    for package in sorted(data["packages"],key=lambda p:p["name"]):
        if not package["source"]:continue
        key=package["name"]+"-"+package["version"]
        f.write(f"{key}  {package['license'] or package['license_file']}  https://crates.io/crates/{package['name']}/{package['version']}\n")
        for p in Path(package["manifest_path"]).parent.iterdir():
            if p.is_file() and p.name.upper().startswith(("COPYING","LICENSE","NOTICE")):
                shutil.copyfile(p,licenses/(key+"-"+p.name))
    if (stage/loader).exists():
        f.write("\nMicrosoft Edge WebView2 SDK loader (x64) from webview2-com-sys. Microsoft SDK terms apply. https://www.nuget.org/packages/Microsoft.Web.WebView2\n")
    f.write("\nSystem webview and optional QEMU, 7-Zip and wimlib are not bundled.\n")
if cross:
    for binary in [stage/cli,stage/app]:
        require(b"PE32+" in subprocess.check_output(["file",binary]),"Windows architecture")
else:
    require(json.loads(subprocess.check_output([stage/cli,"doctor"]))["version"]==version,"CLI smoke")
paths=[]
if system=="Darwin":
    contents=stage/"bitPour.app/Contents"
    (contents/"MacOS").mkdir(parents=True)
    shutil.move(stage/app,contents/"MacOS/bitPour")
    with (contents/"Info.plist").open("wb") as f:
        plistlib.dump({"CFBundleIdentifier":"tech.spillers.bitpour","CFBundleName":"bitPour",
          "CFBundlePackageType":"APPL","CFBundleShortVersionString":version,"CFBundleVersion":version,
          "CFBundleExecutable":"bitPour","NSHighResolutionCapable":True},f)
if system=="Linux":
    package=stage.parent/"deb"
    control=package/"DEBIAN";control.mkdir(parents=True)
    (control/"control").write_text(f"""Package: bitpour
Version: {version}
Section: utils
Priority: optional
Architecture: amd64
Maintainer: SpillersTech <noreply@users.noreply.github.com>
Depends: libwebkit2gtk-4.1-0, libgtk-3-0, libgcc-s1, libc6 (>= 2.36)
Recommends: xdg-desktop-portal, xdg-desktop-portal-gtk
Description: bitPour local disk image workbench (file-backed preview)
""")
    for path in ["usr/bin","usr/share/applications","usr/share/icons/hicolor/128x128/apps","usr/share/doc/bitpour"]:
        (package/path).mkdir(parents=True)
    for name in (cli,app):shutil.copy(stage/name,package/"usr/bin"/name)
    shutil.copy(ROOT/"desktop/icons/icon.png",package/"usr/share/icons/hicolor/128x128/apps/bitpour.png")
    (package/"usr/share/applications/bitpour.desktop").write_text("""[Desktop Entry]
Name=bitPour
Comment=Inspect and verify disk images
Type=Application
Exec=bitpour-desktop
Icon=bitpour
Terminal=false
Categories=Utility;
""")
    for name in ["THIRD-PARTY.txt","LICENSE","README.md"]:shutil.copy(stage/name,package/"usr/share/doc/bitpour")
    shutil.copytree(licenses,package/"usr/share/doc/bitpour/licenses")
    deb=dist/(base+".deb")
    run(["dpkg-deb","--root-owner-group","--build",package,deb])
    run(["dpkg-deb","--extract",deb,stage.parent/"smoke"])
    run([stage.parent/"smoke/usr/bin/bitpour","doctor"])
    paths.append(deb)
if system=="Windows":
    archive=Path(shutil.make_archive(str(dist/base),"zip",stage.parent,stage.name))
    with zipfile.ZipFile(archive) as z:
        require(z.testzip() is None,"archive damaged")
        if (stage/loader).exists():
            require(z.read(base+"/"+loader)==(out/loader).read_bytes(),"Loader missing or altered")
else:
    archive=dist/(base+".tar.gz")
    with tarfile.open(archive,"w:gz") as tar:tar.add(stage,arcname=base)
    with tarfile.open(archive) as tar:require(tar.getmember(base+"/"+cli).size==(out/cli).stat().st_size,"archive damaged")
paths.append(archive)
(dist/"SHA256SUMS").write_text("".join(f"{sha(p)}  {p.name}\n" for p in paths))
inventory={p.name:p.stat().st_size for p in paths+[out/app,out/cli]}
inventory["expanded_bytes"]=sum(p.stat().st_size for p in stage.rglob("*") if p.is_file())
save(dist/"inventory.json",inventory)
print(inventory)
