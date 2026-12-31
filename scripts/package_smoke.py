"""Verify the portable package on its native build host with a fresh raw fixture."""
import json
import platform
import shutil
import tempfile
from pathlib import Path

from common import ROOT, call, require, sha

metadata = json.loads((ROOT / "desktop/tauri.conf.json").read_text())
version = metadata["version"]
system = platform.system()
machine = platform.machine().lower()
dist = ROOT / "artifacts" / version / f"{system}-{machine}"
name = f"bitPour-{version}-{system}-{machine}"
suffix = ".zip" if system == "Windows" else ".tar.gz"
archive = dist / (name + suffix)

for line in (dist / "SHA256SUMS").read_text().splitlines():
    digest, filename = line.split("  ")
    require(sha(dist / filename) == digest, "Archive checksum mismatch")

with tempfile.TemporaryDirectory() as tmp:
    work = Path(tmp)
    # Only unpack the package just created by this build.
    shutil.unpack_archive(archive, work)
    package = work / name
    cli = package / ("bitpour.exe" if system == "Windows" else "bitpour")
    desktop = package / {
        "Windows": "bitpour-desktop.exe",
        "Linux": "bitpour-desktop",
        "Darwin": "bitPour.app/Contents/MacOS/bitPour",
    }[system]
    require(desktop.is_file(), "Desktop binary missing")
    info = call(cli, work, "doctor")
    require(info["version"] == version and not info["raw_device_writes"] and info["physical_writes"] == (system == "Darwin"), "Unexpected build")
    image = work / "smoke.img"
    image.write_bytes(bytes(range(256)) * 4096)
    job = call(cli, work, "write", image, "--raw", "--test-disk")
    output = work / job["operation_id"] / "disk.img"
    require(job["read_back_verified"] and sha(image) == sha(output), "File comparison failed")
    check = call(cli, work, "verify", image, output, "--raw")
    require(check["read_back_verified"], "Repeat verification failed")
    print("PASS packaged CLI, file write, read-back and comparison", version, system, machine)
