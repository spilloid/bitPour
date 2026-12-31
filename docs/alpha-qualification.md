# bitPour 0.1.0-alpha.1 qualification

This historical record covers the internal alpha before the public 0.0.1 release. Its commit IDs and checksums refer to the original local sprint branch. For public package checksums, see [release 0.0.1](https://github.com/spilloid/bitPour/releases/tag/v0.0.1).

**Demo ready for the Linux file-backed path. Overall sprint status is partial.** No host or device is hardware-qualified.

Tested source revision `69536ae561ac28eab97d0d27b09ae979d8ee1fb064fbdc5270071500b3fb39af` on local branch `sprint/alpha-1`, based on `df39a2b`. Packaging correction `97761263cb7057e845628f7610fea860ecc690a96d6004d3db62c78cdc27425b` adds and verifies the Windows loader without changing the engine. This record and selected generated evidence are a separate documentation commit. The Linux guest test also ran on `e825005` before the final VMDK-only compatibility correction. Its source is raw. The hosted workflows have been prepared locally. No hosted run, push, publication, signing or deployment occurred.

## What was exercised

| Host | Build | Launch | Simulation | Physical write | Read-back | Boot |
| --- | --- | --- | --- | --- | --- | --- |
| Debian 12 x86-64 | Unsigned release app and CLI | GTK/WebKit on Xvfb | Desktop, CLI, MCP, raw, sparse, hybrid and Windows media | Disabled | Verified, injected damage detected | QEMU OVMF x86-64 via USB |
| RAM-only Linux guest | musl example | Initramfs | Two emulated USB disks and same-serial replacement | No passthrough | Approved disk matched, decoy unchanged | Linux guest booted by kernel and initramfs |
| Windows 11 x64 | Unsigned GNU cross-build, PE32+ app and CLI | Untested | Untested | Disabled | Untested | Untested |
| macOS Intel | Desktop and CLI cross-checked, no binary | Untested | Untested | Disabled | Untested | Untested |
| macOS Apple silicon | Desktop and CLI cross-checked, no binary | Untested | Untested | Disabled | Untested | Untested |

The Linux worker used a private Debian user namespace, its own process and mount namespaces, a minimal device directory, low-priority compilation and software emulation. Rust stable 1.101.0, TypeScript 4.8.4, QEMU 7.2.22 and matching OVMF 4M files were used. No host block device was exposed. Reproduce on a normal Linux desktop following the [prerequisites](../README.md). No privileged process is needed after setup.

## Commands and evidence

The following commands were run at the repository root. Environment-specific compiler and target-directory settings kept build output separate. The headless run used a dedicated 1120×850 Xvfb display on a Linux worker without a GPU.

```sh
python3 scripts/ui.py
cargo fmt --all -- --check
cargo clippy --release --locked --offline --workspace --all-targets -- -D warnings
cargo test --release --locked --offline --workspace
cargo xtask demo
cargo xtask demo --file-only
cargo xtask test
cargo xtask bench
cargo xtask package
python3 scripts/site.py
```

Run the following only in a dedicated virtual display session. The harness drives the actual window, uses a fresh data directory and deliberately modifies one byte in its newly created test file. It relies on the documented window size and Linux theme.

```sh
export WEBKIT_DISABLE_DMABUF_RENDERER=1
dbus-run-session -- python3 scripts/screen.py "${CARGO_TARGET_DIR:-target}/release/bitpour-desktop"
```

Linux guest prerequisites include a readable Debian 6.1 kernel, corresponding uncompressed modules with a depmod index, static BusyBox, cpio, kmod, QEMU and the Rust musl target. The proof uses a fresh 4 MiB reference and independent 4 MiB test disks. Set `BP_KERNEL` if the modules directory contains multiple versions. This run used `6.1.0-50-amd64`.

```sh
rustup target add x86_64-unknown-linux-musl
cargo fetch --locked
CARGO_TARGET_DIR=/build/guest python3 scripts/guest.py
```

The guest adapter requires only recognized memory or kernel filesystems in visible mount namespaces, no swap, no partitions, no holders or slaves, one USB binding, a nonzero disk sequence and exact geometry. It rechecks before and after acquiring the exclusive handle. The guest needed its separate kernel mount namespace inspected. A second failure exposed a sysfs attribute incorrectly treated as a directory. Both were corrected. Read the [restore hashes](evidence/guest-restore.json) and [swap hashes](evidence/guest-swap.json). Hot swapping during the approval interval produced `BP_REFUSED REPLACED`, with every backing file unchanged.

Raw evidence directories under the worker checkout are `runs/proof-agyz4qe8` (launcher), `runs/proof-nm1rlx0t` (Linux proof), `runs/proof-pzv85sny` (file-only), `runs/checks-idp_huc7` (integration), `runs/guest-bl6qjbit` (USB devices), `runs/desktop-o97htd10` (UI) and `runs/bench-hyaqjc_c` and `runs/bench-v_fj_384` (measurements). Large disposable files are excluded from Git.

### Results

- The [seed](evidence/seed.json) produced two identical 32 MiB reference disks on every final run. The linker initially embedded a changing debug identifier. The build now suppresses it and the demo checks determinism. Both raw and VMDK output hashes equal `97c61d36f75b6854de9282b1ec654ab357d6af42f72aa538bba95f508be04f51`. A 320 KiB container expanded into 33,554,432 bytes. A previously nonzero 64 KiB grain at offset 65,536 read back entirely zero.
- The [write receipt](evidence/receipt.json) records successful read-back. The separate [boot record](evidence/boot.json) associates the same operation with the exact captured marker `BITPOUR_BOOT_OK 6eda732ee5013bb3ed63`. QEMU saw only the written disk as USB media. No host firmware configuration changed.
- Byte 1,200,000 was flipped in a disposable copy. Verification returned 3 and the [failed receipt](evidence/corrupted.json) locates the affected byte. A disk one sector short produced exit 2, [zero bytes written](evidence/refused.json) and an unchanged comparison file. The file-only run recorded boot as untested.
- The Linux workbench was captured in [ready](evidence/ui/ready.png), [blocked](evidence/ui/blocked.png), [writing](evidence/ui/writing.png), [verified](evidence/ui/verified.png) and [failed](evidence/ui/failed.png) states. Changing byte 87 in the 96 MiB file during the live write produced the interval [87, 88) and suppressed success.
- Eight Rust tests covered alignment, guards, malformed formats, expired approval, replacement and changed input, links, cancellation, contention, short writes, full disk, failed sync, unplug, mismatch, FAT length boundaries, path escapes and harmless Apple tool arguments. The integration checks also killed a live job and recovered its pending record, compared MCP and CLI plans, and rejected injected approval without creating a target.
- xorriso generated a positive ISOLINUX hybrid and an optical-only control. QEMU generated VMDK fixtures. Repeated runs uncovered and fixed a rejection of valid unpadded hexadecimal CIDs. Parent chains, bad extents, offsets and unsupported flags were refused.
- Setup directory, ISO and UDF controls each produced a real FAT32 partition. Synthetic loader and Setup files carry no Microsoft code. wimlib split five independent resources with a 1 MiB limit. mtools recovered all eight output files and wimlib applied the recovered SWM set. All resource hashes matched. See the [UDF result](evidence/windows.json). The 4 GiB boundary was simulated. No genuine OS installation, real oversized WIM, production signing or Secure Boot test was performed.
- The site link check resolved nine links and assets at `/bitPour/`. Deployment requires a separate manual workflow on main.

### Distribution and resource measurements

The [Linux inventory](evidence/linux-inventory.json) and [Windows inventory](evidence/windows-inventory.json) report bytes. The base application uses the system webview. There is no privileged helper to install in this preview. Both packages meet the 15 MiB compressed target.

| Output | Compressed MiB | Expanded portable tree MiB | Desktop / CLI MiB | Check |
| --- | ---: | ---: | ---: | --- |
| Linux x86-64 | 3.08 tar.gz, 1.95 deb | 10.52 | 6.82 / 1.34 | Debian package extracted and CLI executed, archive inspected, [SHA-256](evidence/linux-SHA256SUMS) checked |
| Windows x64 | 5.59 ZIP | 14.62 | 10.47 / 1.83 | PE headers and DLL imports inspected, ZIP CRC and [SHA-256](evidence/windows-SHA256SUMS) checked |

On the build host the files are under `artifacts/Linux-x86_64/` and `artifacts/Windows-x86_64/` in the worker checkout. Each directory contains its own `SHA256SUMS` and `inventory.json`. The archives include third-party license material. A PE import check found the dynamic WebView2 loader on GNU. The final ZIP verifies that its 160,880-byte x64 loader matches the one provided by the locked dependency. A separate [WebView2 runtime](https://learn.microsoft.com/en-us/microsoft-edge/webview2/concepts/distribution) is still required. No production signature or release was issued.

```sh
rustup target add x86_64-pc-windows-gnu x86_64-apple-darwin aarch64-apple-darwin
RUSTFLAGS="" cargo check --locked --target x86_64-pc-windows-gnu -p bitpour
RUSTFLAGS="" cargo check --locked --target x86_64-apple-darwin -p bitpour
RUSTFLAGS="" cargo check --locked --target aarch64-apple-darwin -p bitpour
CARGO_TARGET_DIR=/build/windows RUSTFLAGS="" python3 scripts/package.py --windows-cross
export CC_x86_64_apple_darwin=clang-14 CC_aarch64_apple_darwin=clang-14
export AR_x86_64_apple_darwin=llvm-ar-14 AR_aarch64_apple_darwin=llvm-ar-14
RUSTFLAGS="" cargo check --offline --locked -p bitpour-desktop -p bitpour --target x86_64-apple-darwin
RUSTFLAGS="" cargo check --offline --locked -p bitpour-desktop -p bitpour --target aarch64-apple-darwin
```

The default Linux C compiler rejected the Apple Objective-C flags. Clang 14 and LLVM ar 14 completed both Mac target checks without linking. Linking, bundling and launch still require a Mac development host.

Shared runtime sizes on Debian 12 from installed-size package metadata for GTK 3, WebKitGTK and JavaScriptCore total 131.52 MiB. Optional QEMU system x86, qemu-utils and OVMF packages total 63.79 MiB. Optional 7-Zip, wimtools and libwim total 4.50 MiB. These are direct package figures, excluding transitive dependencies. No first-run download is hidden in the binaries.

The [desktop measurement](evidence/ui/footprint.json) timed a fresh process and data directory to the first visible window at 0.49 s. The OS file cache was not purged. This is a new-process launch on a shared machine, not a cold-cache measurement. Sampling process-tree smaps every 100 ms gave 204.1 MiB idle and 220.7 MiB peak PSS. Summed RSS, which double-counts shared pages, was 364.1 and 382.6 MiB. **Idle memory missed the 100 MiB target.** The [process breakdown](evidence/ui/processes.json) attributed 98.4 MiB to the WebKit web process, 28.4 MiB to its network process and 77.3 MiB to the desktop. The network process is part of the webview even for local content.

The [release measurements](evidence/benchmark.json) used a shared Linux worker, low scheduling priority and fresh files on the same filesystem. MiB/s uses the bytes written or verified divided by the time for that phase. Reference and destination were prefilled. Both bitPour and GNU dd used 1 MiB buffered transfers, a final fsync and a discard-cache advice request before read-back. The baseline uses `dd conv=notrunc,fsync` then `cmp`. It omits hashing and receipts. Engine verification includes independent SHA-256 and byte comparison. Wall time includes inspection, approval checks, prefill and receipts.

| Size | Write MiB/s | Verify MiB/s | dd MiB/s | cmp MiB/s | Wall s |
| --- | ---: | ---: | ---: | ---: | ---: |
| 32 MiB | 63.4 | 107.0 | 109.6 | 1060.9 | 1.39 |
| 256 MiB | 43.8 | 47.2 | 80.1 | 202.3 | 23.09 |

A [second run](evidence/benchmark-repeat.json) measured 97.9 / 48.2 MiB/s for the 32 MiB write and verification and 109.5 / 103.9 MiB/s at 256 MiB. Concurrent worker load and filesystem caches varied considerably. Neither run is a controlled hardware benchmark. Disabling compositing in another [probe](evidence/ui/compositing-off.json) left the idle tree at 203.7 MiB PSS. This setting was not adopted.

The results are disposable filesystem measurements and do not predict USB speeds. The engine uses 1 MiB data buffers and caps the VMDK map at 4,194,304 32-bit entries. The verification pass reuses the stream hash from the write phase, retains a byte comparison, and hashes the read-back independently.

## Open qualification gaps

- The shipping UI and CLI create new files only. The product has no production privilege broker, unattended writer, physical ejection or offline secondary SSD route. The guest adapter is isolated from host commands. Discovery uses sysfs, Windows SetupAPI or macOS diskutil and reports exclusions. Full Windows volume locks, APFS claims, storage-pool mapping and normal Linux desktop authorization are unfinished. See [manual qualification](hardware.md).
- Apple inspection validates a conservative full-app shape and Apple signature on macOS. Mapping a volume, determining installer compatibility and invoking the real utility remain disabled. Only argument construction was executed with a harmless stand-in.
- Desktop automation covered raw test media. Windows media and VMDK were exercised through the shared engine and CLI. Installer cancellation is cooperative between files and external tool steps. Native installer UI, portal picker and drag-and-drop still need interactive per-OS checks.
- The raw fallback requires explicit selection and recognizes a conservative set of incompatible signatures. Identification cannot establish that arbitrary bytes are safe to boot. Use trusted offline input and a private run directory. Inspection failures before a job exists are returned as errors without a job receipt. Verification uses a retained handle and a Linux page-cache hint. Controller caches and physical persistence are outside this proof.
- MCP offers read-only tools with a fixed input. It cannot authorize a device or interact with a production broker. Sandbox escape, malicious same-user directory races and host hotplug behavior have not been independently audited.
- The [QEMU sparse implementation](https://github.com/qemu/qemu/blob/master/block/vmdk.c), [Rust UEFI target documentation](https://doc.rust-lang.org/rustc/platform-support/unknown-uefi.html), [Windows Setup split-media guidance](https://learn.microsoft.com/en-us/windows-hardware/manufacture/desktop/install-windows-from-a-usb-flash-drive?view=windows-11) and [wimlib split documentation](https://wimlib.net/man1/wimsplit.html) informed the fixture and transformation checks.
