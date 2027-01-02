# bitPour

A local disk-image workbench from SpillersTech. **[bitPour 0.1.0](https://github.com/spilloid/bitPour/releases/tag/v0.1.0)** · [Website](https://spilloid.github.io/bitPour/)

![A 96 MiB synthetic image in the Linux workbench](site/workbench.png)

bitPour inspects an offline image, previews the byte range and restores it into a new private file. It hashes the decoded stream, flushes the output and reads it back. The desktop, CLI and local MCP server share the Rust engine. The macOS build can also create Windows x64 installation media on a dedicated, already mounted FAT32 USB stick. Raw device writes remain disabled.

## Create Windows 11 media on a Mac

Download [bitPour 0.1.0](https://github.com/spilloid/bitPour/releases/tag/v0.1.0) for Apple silicon or Intel. Physical USB creation is available on macOS. Windows and Linux support private test images. See [USB testing and limits](docs/windows-usb.md) for what has been exercised.

During release testing on an Intel Mac, bitPour activated a staged Windows 11 installer on a 15.7 GB FAT32 USB stick. All 978 files matched the source after activation. The operator then reported a successful Windows 11 installation from that stick.

1. Start with a trusted [Windows 11 x64 download](https://www.microsoft.com/software-download/windows11) or an existing Windows installer. Use a separate disposable USB stick with one FAT32 partition and enough free space for a second copy of the Setup files. Back up anything important first.
2. Select **Setup folder…** and choose the directory containing `setup.exe`, `efi` and `sources`. A mounted installer works. For an ISO, choose **Choose image…** and **Check Setup**. Direct ISO extraction needs 7-Zip. Splitting an oversized WIM needs wimlib. The app also checks the usual Homebrew binary directories.
3. Select the intended USB by name and capacity. The default destination is a new test file. Use **Refresh** after reconnecting a drive. Review the model, free space and attachment ID. Select **Review USB write**. Check the destination again in the Mac dialog. Cancel if anything is unclear.
4. Keep both drives attached through both read-backs. bitPour stages new files, checks them, moves conflicting top-level items into `BITPOUR-PREVIOUS-<job>` and activates the EFI folder last. The previous boot menu will be replaced. Other files and the old volume label remain. This does not sanitize the drive.
5. After **Read-back verified**, eject in Finder and wait for confirmation. On the intended PC, use the one-time UEFI boot menu. Reaching Windows Setup confirms boot on that machine. Exit before selecting a disk unless you intend to install Windows.

The CLI offers the same local confirmation on macOS. Substitute the source folder and current attachment ID. The last command can recheck listed files after remounting the stick using the job ID in the receipt.

```sh
bitpour devices
bitpour windows-plan "/Volumes/WINDOWS"
bitpour windows-usb "/Volumes/WINDOWS" --target ATTACHMENT_ID
bitpour windows-check JOB_ID "/Volumes/MYUSB"
```

The USB writer accepts a removable, external USB disk with one mounted, writable FAT32 partition, 512-byte logical sectors and a resolved backing store. It refuses APFS, ambiguous storage, multiple partitions, busy claims, the source drive and insufficient free space. There is no automatic target selection, formatting, privilege escalation or unattended confirmation.

## Try the file-backed demo

[Download bitPour 0.1.0 from GitHub Releases](https://github.com/spilloid/bitPour/releases/tag/v0.1.0). Packages are unsigned. Check the matching line in `SHA256SUMS` before opening one. Use the release page for the current platform list.

- **Linux x86-64** · Extract the tarball and run `./bitpour-desktop` with GTK 3, WebKitGTK 4.1 and a working desktop portal. A Debian package is also available.
- **Windows x64** · Extract the entire ZIP together and open `bitpour-desktop.exe` with WebView2 installed.
- **macOS** · Use the archive matching your processor when available. An unsigned, unnotarized app may be blocked by macOS. Building from source is also supported.

1. Click **Try with a test disk**. The built-in 96 MiB raw image is synthetic.
2. Select 32 MiB to see the capacity refusal. Select **Match image size** to proceed.
3. Confirm **Write test disk**. A new file receives the pattern `0xA5`, then the image. **Cancel** stops the job. The original remains read-only.
4. Use **Copy receipt** after read-back. The sample demonstrates data integrity. It has no bootloader.

To use your own image, drop a single regular file or choose it in the picker. For a flat image, confirm **Use as flat raw** only if you know the format. Choose the test capacity explicitly. Allow room for the entire logical disk. A 9 GiB container with an 80 GiB virtual disk needs at least 80 GiB.

Find desktop jobs under the per-user local data directory in `tech.spillers.bitpour/runs/` (Linux defaults to `~/.local/share`, macOS to `~/Library/Application Support`, Windows to `%LOCALAPPDATA%`). The CLI defaults to `./runs`. Each job owns a random `bp-…` folder. Keep these folders private. They contain disk data, and installer jobs also retain extracted files. Remove unneeded job folders after the application exits.

## Build from source

Use current stable Rust with Cargo, Python 3.11 or later and TypeScript 5 (the `tsc` executable on PATH). The shipping binaries need no JS runtime or Python. The CLI builds without desktop dependencies.

- Linux x86-64 build hosts need a C toolchain, pkg-config, GTK 3, WebKitGTK 4.1, librsvg, OpenSSL, libayatana-appindicator and a working desktop portal.
- macOS requires Xcode command-line tools and the system WKWebView. Intel and Apple silicon each need native qualification.
- Windows 11 x64 requires MSVC C++ build tools, Windows SDK and WebView2. Use Python on PATH. Check the WebView2 runtime separately.
- For either fixture demo, add the Rust UEFI target and `qemu-img`. The Linux full proof also needs `qemu-system-x86_64` and a matching OVMF 4M firmware pair. For Windows media, install 7-Zip with ISO/UDF support (`7zz` or `7z`) and wimlib with `wimlib-imagex` to split large WIMs. All are explicit dependencies.

On a dedicated Debian 12 development machine, the package list for the desktop, VM and extended integration checks is

```sh
sudo apt-get install build-essential pkg-config libgtk-3-dev libwebkit2gtk-4.1-dev \
  librsvg2-dev libssl-dev libayatana-appindicator3-dev xdg-desktop-portal-gtk \
  python3 node-typescript qemu-system-x86 qemu-utils ovmf 7zip wimtools \
  mtools xorriso isolinux syslinux-common genisoimage
rustup target add x86_64-unknown-uefi
cargo fetch --locked
```

Run from the repository root after dependency setup.

```sh
cargo xtask ui
cargo run --release --locked --offline -p bitpour-desktop
cargo build --release --locked --offline -p bitpour
cargo xtask package
```

Packages, dependency notices, inventory and SHA-256 checksums are generated under `artifacts/` or inside the packages. Check them with `sha256sum -c SHA256SUMS` from that folder. A checksum alone cannot authenticate the publisher. Release 0.1.0 is unsigned.

## Prove the write offline

```sh
cargo xtask demo --file-only
cargo xtask demo
```

The first command skips emulation. The second is for a Linux development machine. Both run as a normal user, use fresh fixtures and require no network after setup. Set `OVMF_DIR` to override `/usr/share/OVMF`. Allocate at least 200 MiB per run plus Cargo build space. Each run prints its evidence directory under `runs/proof-*`. See `seed.json`, `evidence.json`, `progress.log`, `bp-*/receipt.json` and, in the full demo, `serial.log` and `qemu.log`.

The seeded Rust application writes a fixture-specific serial marker. QEMU is a test dependency for sparse conversion and emulation. The product decodes VMDK grains itself. The proof independently hashes the raw reference and both outputs, checks the unallocated grain, tests the first mismatch and checks a target one sector too small. Only the written VMDK output goes to the guest USB controller. Software emulation, fresh OVMF variables, no networking and an isolated unsigned guest leave host Secure Boot untouched.

The operation receipt ends at read-back. Its boot field remains false. Only the separate evidence record can associate a serial witness with that output. The proof covers this guest path. Real hardware, drivers, Windows Setup, Apple boot policy and Secure Boot need separate tests.

## CLI and local MCP

```sh
bitpour doctor
bitpour devices
bitpour inspect lab.vmdk
bitpour plan lab.vmdk --capacity 85899345920
bitpour write lab.vmdk --test-disk
bitpour write fixture.img --raw --test-disk
bitpour verify fixture.img runs/bp-EXAMPLE/disk.img --raw
bitpour receipt bp-EXAMPLE
bitpour windows-plan setup.iso
bitpour windows-build setup.iso --test-disk
bitpour mac-plan "/Applications/Install macOS Tahoe.app"
bitpour --runs runs mcp lab.vmdk
```

Replace example paths and IDs with your own. JSON goes to stdout, progress to stderr. Help and usage errors follow standard CLI conventions. Exit codes are 0 for success, 2 for invalid input or refusal, 3 for execution or verification failure, and 130 for cancellation. Use Ctrl+C in the foreground session. Cancellation is cooperative. Long inspection, filesystem calls or external tools may have to finish first. There is no background writer.

MCP is opt-in newline-delimited JSON-RPC over stdio. Start it with one operator-selected source and a trusted private runs directory. The tools are `inspect`, `plan`, `monitor`, `receipt` and `stage`. Only a capacity or a receipt ID is accepted where applicable. Staging returns a preview and a denial because the trusted physical approval surface is unavailable. There is no MCP write, path-selection, shell or approval tool.

## Compatibility and limits

| Source | Host implementation | Intended boot OS or environment |
| --- | --- | --- |
| Raw IMG | Shared engine, explicit flat selection, 512 or 4096 B whole sectors | Image-dependent. Generated x86-64 UEFI fixture tested on Linux |
| Hybrid ISO | Positive ISOLINUX hybrid MBR, ISO9660 and El Torito checks | Linux BIOS-style layout. Byte comparison only |
| VMware | Standalone v1 monolithicSparse, 64 KiB grains, 512 B units, redundant tables, bounded to 256 GiB | Guest firmware, storage drivers and bootloader may need changes |
| Setup tree, ISO, UDF | FAT32 test image on every platform. Existing FAT32 USB on Mac | Windows UEFI. Physical file installation is limited to x64 |
| Full installer app | macOS read-only provenance check. Automatic execution disabled | Apple installer compatibility, APFS volume mapping and elevation unqualified |
| DMG, optical-only, layered and other virtual containers | Refused when recognized | Unsupported |

Use a fully shut-down, consistent VM export. Keep the embedded extent basename unchanged. The decoder never resolves paths from descriptors. Snapshots, split extents, parent references, dirty images, compression and unsupported metadata are refused. Unknown inputs cannot be identified perfectly. Explicit flat mode is for an operator-confirmed disk. No automatic resizing, partition repair, secure erasure, physical eject or rollback is offered.

The Setup builder uses private staging space and generates `setup.img`. It requires one EFI loader, `setup.exe`, `sources/boot.wim` and exactly one install WIM, ESD or consecutive split WIM set. It supports a conservative ASCII path subset, 20,000 files, 32 GiB per input and 48 GiB total. Allow space for the source tree, transformed parts and output. An oversized ESD is refused. Large WIMs are split before creating the output, verified and checked against the FAT file limit. Pre-split SWMs retain their original names and bytes. For solid-compressed SWMs, bitPour checks archive identity, part ordering, resource bounds and file hashes. Only Windows applying the image proves that those resources are usable. Layout and file hashes do not establish executable authenticity. Use trusted original media.

## Recovery and maintenance

For an interrupted USB job, leave the drive connected until the job stops. Check the receipt, `BITPOUR-STAGE-<job>` and `BITPOUR-PREVIOUS-<job>` before making further changes. Activation involves several separate renames. A failure during activation may leave a mix of old and new folders. Preserve these folders and avoid booting incomplete media. There is no automatic rollback or retry.

For an interrupted test file, check `bitpour doctor` or reopen the workbench. Inspect the recorded job ID. A pending record with no live lock is incomplete. Discard that private output, preserve the source and begin a fresh review. Jobs never resume automatically. If storage fills before a final receipt is saved, keep treating the pending record as incomplete.

Run `cargo xtask ui`, `cargo fmt --all -- --check`, `cargo clippy --locked --workspace --all-targets -- -D warnings`, `cargo test --locked --workspace`, then `cargo xtask test` and the VM proof on Linux. See [earlier alpha qualification](docs/alpha-qualification.md) for the additional headless UI, benchmark and emulated-device checks.

Add formats in `engine/src/image.rs` with bounded positive identification, checked arithmetic, explicit refusals and an independent reference. Keep source reads unprivileged. Changes to physical adapters require independent whole-device and backing-store resolution, one-shot approval, a retained exclusive handle, identity rechecks, read-back and the [hardware sheet](docs/hardware.md). Do not expose the guest harness as a host write path.

Licensed under the [MIT license](LICENSE).
