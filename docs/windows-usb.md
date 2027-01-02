# Windows USB test record

Version 0.1.0 adds physical Windows x64 USB creation on macOS. Version 0.0.1 remains file-backed. Use only trusted Windows media, a spare FAT32 USB drive and a separate source. Do not use a boot drive, recovery drive or the only copy of any data.

## Scope

The Mac writer changes files on an existing FAT32 volume. It never opens a raw device for writing. It only considers a single-partition, physical, removable USB disk with a resolved IOMedia attachment, backed by a distinct device from the source and the receipt folder. A connected drive without a serial number is distinguished by its live IOKit registry entry, device mapping, partition identity and geometry. Reconnecting invalidates the old selection.

The local dialog defaults to Cancel. It covers a single short-lived plan containing the target and the source manifest. Disk Arbitration reserves the disk during the operation. The writer holds the destination directory open, creates files exclusively relative to that directory, checks every digest and rechecks the attachment and original top-level layout before moving any previous boot files. This reservation does not prevent ordinary applications from editing files on a mounted volume. Close other applications that use the stick.

A dedicated drive is important. Old files outside the incoming top-level names are retained. This is neither sanitization nor a new partition table. The old partition label may still name the previous operating system. Conflicting items are preserved in a job-specific folder. If interrupted, inspect the recorded moved and activated names where available. Activation is a series of renames. Do not rely on automatic recovery or boot a partially updated drive.

## Verification

- After copying, every file is flushed, reopened with the Mac cache-control flag and hashed. After activation, the same check runs against the final names. A successful read-back cannot rule out a controller cache or predict future flash failures.
- A local receipt includes the file manifest, operation and attachment identifiers, counts, timings and outcome. Keep receipts local if they reveal filenames. Use `bitpour --runs RUNS windows-check JOB_ID MOUNT_POINT` to recheck the installed files after remounting. This only covers the listed files and requires the original receipt.
- The separate image builder creates a private MBR and FAT32 image. Its receipt includes the whole image digest. Run `python3 scripts/windows_boot.py RUN_DIRECTORY` on an isolated Linux worker with QEMU, OVMF and ImageMagick. The optional `--scratch-disk` creates a fresh blank virtual disk. The harness takes screenshots for operator review and never sets a boot verdict automatically. Keep Windows files, logs, screenshots and virtual disks out of Git.
- Installer startup, successful Windows image application, boot on a specific PC and Secure Boot are separate checks. A file hash comparison alone establishes none of them.

## Reproduce the automated checks

```sh
cargo fmt --all -- --check
cargo clippy --release --locked --workspace --all-targets -- -D warnings
cargo test --release --locked --workspace
cargo xtask test
cargo xtask package
python3 scripts/package_smoke.py
```

The generated fixtures cover existing split media, missing parts, inconsistent identities, truncation, the FAT limit, WIM splitting, an independent apply, stale plans, link refusal and deliberate damage. The directory transfer tests use isolated scratch folders. The Mac workflow never writes to attached hardware.

## If activation stopped before any boot item moved

If the original receipt says `Failed`, the complete copy was staged, and both `moved` and `activated` are empty, a separate macOS command can check that stage. Use the original attachment, source, runs folder and job ID. Each new plan needs fresh local confirmation. A changed source, missing part, altered stage, additional executable or earlier partial activation must stop the operation. Keep both sticks connected.

```sh
bitpour --runs RUNS windows-activate SOURCE --target ATTACHMENT_ID --previous JOB_ID
```

The new job compares the source with the previous manifest, checks the staged files and promotes the verified directories. The new receipt identifies the earlier job in `staged_by`. Its byte count covers the original staged copy. The new job writes no second payload. Use the new job ID to run `windows-check` after activation.

### When the USB was disconnected

Disconnection invalidates the old plan. On macOS, inspect the output of `bitpour devices` again and identify the intended GPT drive. Request a new plan explicitly. Never use a disk number or the previous attachment ID for the new target.

```sh
bitpour --runs RUNS windows-activate SOURCE --target NEW_ATTACHMENT_ID --previous JOB_ID --reconnected
```

The new job compares a private receipt digest covering the GPT partition UUID, FAT volume identity, model, label, capacity and geometry. These values can be cloned. Physically check the destination and the new attachment ID in the dialog. The writer rechecks the current attachment under a claim, verifies every staged file before moving boot items and reads them back afterwards. A disconnect stops the job. There is no automatic retry.

For older receipts without a volume digest, this command also requires `--legacy-attachment REGISTRY_ID:PARTITION_UUID` from independent records made before disconnection. Keep those values private. The original port path, disk and partition names, device number, volume metadata and original receipt ID must all match. If the original records are unavailable, stop. Do not edit the receipt or guess the values.

## Release candidate observations

The [sanitized record](evidence/0.1.0-rc.1/windows.json) separates the attempted hardware operation from the independently built disk image. The source was an existing Windows 11 x64 build 26200 installer with two Microsoft split WIM files. Its authenticity was not independently established. A private long-name UDF fixture made from that tree reproduced all 978 names and lengths. This fixture is separate from an original Microsoft ISO download.

| Check | Result |
| --- | --- |
| [Native build and package checks](https://github.com/spilloid/bitPour/actions/runs/53043199617) | Both Mac architectures and Windows x64 passed on revision `2b3bffc`. The Intel desktop launched on a Mac. |
| Linux desktop | A 96 MiB sample passed and intentional damage at byte 87 produced a failed result. |
| Linux private FAT32 image | 6,430,046,250 bytes verified across 978 files. All manifest hashes matched those computed independently from the Mac source. |
| Intel Mac, one 15.7 GB GPT FAT32 flash drive | The initial write staged 6,430,046,250 bytes in 357.89 seconds. The staged hashes matched. Root validation refused activation before any old boot item moved. |
| Corrected Mac writer | The new review reached the local dialog. No approval arrived within the window, so the operation ended with no activation. |
| [Reconnected drive and new CLI review](https://github.com/spilloid/bitPour/actions/runs/53299087896) | All 13 engine tests passed on Intel macOS and Linux. The local hardware run on revision `7ed1f6b` verified all 978 files before and after activation. macOS confirmed ejection separately. |

The first refusal exposed an AppleDouble metadata file created by macOS for the stage. The corrected writer checks the companion's exact name and header, inspects the stage for unexpected items and preserves leftover metadata with the backup. Directory fixtures include valid and invalid companions and an unexpected executable.

The reconnected drive passed a new local review. The original source manifest matched the earlier job. A full check of the stage took 89.146 seconds. The writer moved the old boot items into a backup, then activated Windows Setup with EFI last. Read-back of 6,430,046,250 bytes from the final paths took 90.400 seconds. The job reused the staged payload.

An independent check found the backup items, confirmed the same GPT and FAT identities and matched the EFI loader and BCD hashes. The loader was an x86-64 EFI application. The writer exited before macOS ejected the drive, so the separate removal record carries the ejection result.

### Physical Windows 11 installation

On January 2, 2027, the operator reported that the verified stick successfully installed Windows 11 on a physical PC. The test used the release candidate on an Intel Mac, with separate staging and activation jobs. The original receipt records the writer's read-back result. The later installation report is separate evidence. PC model, firmware settings and Secure Boot status were not recorded. This result does not qualify a fresh single-pass run of the release package, every PC, or other host architectures.

The installed wimlib 1.13.5 rejected the existing solid-compressed SWM resource table. The writer preserves these existing parts and checks their header fields, resource bounds and full file hashes. It reports this limited verification separately from the resource verification used when bitPour itself splits a WIM. Keep the original installation media.

The read-only receipt checker was also tested against the unchanged Setup tree on Linux. The first check revealed that ISO and FAT readers can report different capitalization from the original directory. The checker now matches ASCII names case-insensitively and refuses duplicate spellings. A new check of all 978 files passed. The mixed-case fix is a later source change than the linked native packages.

### Windows 11 Setup boot

The SHA-256 digest of the private image matched its construction receipt before boot. QEMU presented that image in snapshot mode as the only USB mass-storage device. The third trial reached **Windows 11 Setup → Select language settings**. No other disk or network was attached. The private screenshot's SHA-256 is in the sanitized record. The USB image in the VM was constructed separately from the same source files. Its layout differs from the existing GPT flash drive.

The first two trials reached the loader and then showed a blank display. The working configuration used Q35, a Haswell-noTSX CPU model, two virtual CPUs, TCG, 2,304 MiB RAM, Bochs graphics, xHCI, removable USB storage and fresh OVMF variables. Several settings changed together, so this test does not isolate a single cause. The harness now defaults to those settings. The PE boot WIM passed the independent wimlib resource check.

The shared Linux worker had roughly 4 GiB available before starting the VM. That left insufficient headroom for a dedicated 4 GiB guest plus the existing live workloads. This was a Setup boot test. A complete install still needs a suitable environment meeting the [Windows 11 requirements](https://learn.microsoft.com/en-us/windows/whats-new/windows-11-requirements), a blank target, and a separate verdict. No existing OS disk was used.
