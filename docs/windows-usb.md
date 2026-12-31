# Windows USB test record

This branch develops 0.1.0. The published 0.0.1 build remains file-backed. Use only trusted Windows media, a spare FAT32 USB drive and a separate source. Do not use a boot drive, recovery drive or the only copy of any data.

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
