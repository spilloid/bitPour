# Manual device qualification

This worksheet covers future raw-device qualification. The [Mac Windows USB sprint](windows-usb.md) uses mounted FAT32 file operations. It grants no qualification for raw devices, other hosts or other drives. Never use the guest harness to bypass host policy.

| Host | Expendable USB drive | Expendable USB SSD |
| --- | --- | --- |
| Windows 11 x64 | Untested | Untested |
| Linux x86-64 | Untested | Untested |
| macOS Intel | Untested | Untested |
| macOS Apple silicon | Untested | Untested |

Record a separate row for each build, adapter, operation and device. Keep private inventory identifiers outside the repository.

- [ ] Record host version, build revision, adapter, firmware mode, fixture seed and reference hash.
- [ ] Obtain operator authorization for erasing this exact expendable device for this specific test. Confirm the backup is independent and recoverable.
- [ ] Record model, bus, capacity, sector sizes, serial suffix, attachment instance and affected volume names. Disconnect unrelated expendable media.
- [ ] Trace OS, recovery, swap, pool, source, working storage and receipt dependencies to their backing disks. Stop on any conflict or unresolved mapping.
- [ ] Review the exact write range and cleanup policy. Check that too-small, busy, denied elevation, unplug and stale approvals fail before mutation.
- [ ] Confirm locally. Record exclusive acquisition and identity revalidation. Confirm write completion, flush, cache policy and read-back digests.
- [ ] Record OS release or ejection separately. Wait for OS confirmation before removal. If verification fails, preserve the receipt and quarantine the media.
- [ ] Optionally observe boot on designated hardware with its original security policy. Record firmware, device and result separately.
- [ ] Record operator, time, sanitized receipt ID, logs and verdict. Scope any qualification to this combination only.
