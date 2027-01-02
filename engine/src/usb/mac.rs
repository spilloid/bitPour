//! A deliberately narrow target class. Only a single mounted FAT32 partition
//! on a removable, physical, external USB disk. No inferred APFS mappings.
use super::identity::{Layout, Target};
use super::*;
use plist::Value as P;
use serde_json::{json, Value};
use std::process::Command;
mod claim;

fn plist(cmd: &str, args: &[&str]) -> Result<P> {
    let data = Command::new(cmd).args(args).output()?;
    ensure!(
        data.status.success() && data.stdout.len() < 16 * 1024 * 1024,
        "macOS storage discovery failed"
    );
    Ok(P::from_reader(io::Cursor::new(data.stdout))?)
}
fn get<'a>(p: &'a P, key: &str) -> Result<&'a P> {
    p.as_dictionary()
        .and_then(|m| m.get(key))
        .context("Missing device metadata")
}
fn text<'a>(p: &'a P, k: &str) -> Result<&'a str> {
    get(p, k)?.as_string().context("Invalid disk string")
}
fn int(p: &P, k: &str) -> Result<u64> {
    get(p, k)?
        .as_unsigned_integer()
        .context("Invalid disk number")
}
fn flag(p: &P, k: &str) -> Result<bool> {
    get(p, k)?.as_boolean().context("Unknown disk property")
}
fn items(p: &P) -> Result<&[P]> {
    Ok(p.as_array().context("Missing device array")?)
}
fn info(name: &str) -> Result<P> {
    plist("/usr/sbin/diskutil", &["info", "-plist", name])
}

struct Disk {
    target: Target,
    free: u64,
    cluster: u64,
}
fn disk(entry: &P, registry: &P) -> Result<Disk> {
    let name = text(entry, "DeviceIdentifier")?;
    ensure!(
        name.strip_prefix("disk")
            .is_some_and(|s| !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit())),
        "Invalid whole disk"
    );
    let parts = items(get(entry, "Partitions")?)?;
    ensure!(
        parts.len() == 1
            && matches!(
                text(entry, "Content")?,
                "FDisk_partition_scheme" | "GUID_partition_scheme"
            ),
        "Require a single dedicated FAT32 partition"
    );
    let part = &parts[0];
    let child = text(part, "DeviceIdentifier")?;
    ensure!(
        child == format!("{name}s1")
            && matches!(
                text(part, "Content")?,
                "Windows_FAT_32" | "Microsoft Basic Data"
            ),
        "Unsupported partition type"
    );
    let whole = info(name)?;
    let volume = info(child)?;
    for (p, dev) in [(&whole, name), (&volume, child)] {
        ensure!(
            text(p, "DeviceIdentifier")? == dev
                && text(p, "BusProtocol")? == "USB"
                && !flag(p, "Internal")?
                && !flag(p, "OSInternalMedia")?
                && !flag(p, "SystemImage")?
                && !flag(p, "RAIDMaster")?
                && !flag(p, "RAIDSlice")?
                && int(p, "DeviceBlockSize")? == 512,
            "Protected, virtual or unsupported storage"
        );
    }
    ensure!(
        text(&whole, "VirtualOrPhysical")? == "Physical"
            && flag(&whole, "WholeDisk")?
            && flag(&whole, "RemovableMedia")?
            && flag(&whole, "Ejectable")?
            && flag(&whole, "WritableMedia")?
            && text(&volume, "ParentWholeDisk")? == name
            && !flag(&volume, "WholeDisk")?
            && flag(&volume, "WritableVolume")?
            && text(&volume, "FilesystemName")? == "MS-DOS FAT32"
            && text(&volume, "FilesystemType")? == "msdos",
        "Need removable writable FAT32 USB media"
    );
    let mount = PathBuf::from(text(&volume, "MountPoint")?);
    ensure!(
        mount.parent() == Some(Path::new("/Volumes"))
            && mount.canonicalize()? == mount
            && text(part, "MountPoint")? == mount.to_str().unwrap_or(""),
        "Unsupported mount point"
    );
    let dev = mount.symlink_metadata()?.dev();
    ensure!(
        dev != fs::metadata("/")?.dev() && dev == fs::metadata(format!("/dev/{child}"))?.rdev(),
        "Unresolved backing store"
    );
    let mut matches = items(registry)?
        .iter()
        .filter(|d| text(d, "BSD Name").ok() == Some(name));
    let io = matches.next().context("Missing attachment")?;
    let bytes = int(&whole, "TotalSize")?;
    ensure!(
        matches.next().is_none()
            && text(io, "IOObjectClass")? == "IOMedia"
            && flag(io, "Whole")?
            && flag(io, "Writable")?
            && int(io, "Size")? == bytes
            && int(entry, "Size")? == bytes
            && int(io, "Preferred Block Size")? == 512,
        "Unstable attachment"
    );
    let attachment = int(io, "IORegistryEntryID")?;
    let label = text(&volume, "VolumeName")?;
    let model = text(&whole, "IORegistryEntryName")?;
    ensure!(
        [label, model]
            .iter()
            .all(|s| s.len() <= 100 && s.is_ascii() && !s.chars().any(char::is_control)),
        "Ambiguous device label"
    );
    let layout = Layout {
        kind: text(part, "Content")?.into(),
        size: int(part, "Size")?,
        volume_uuid: text(&volume, "VolumeUUID")?.into(),
        offset: int(&volume, "PartitionMapPartitionOffset")?,
        scheme: text(entry, "Content")?.into(),
        partition_uuid: text(part, "DiskUUID").ok().map(str::to_owned),
    };
    let mut target = Target {
        id: String::new(),
        model: model.into(),
        volume: label.into(),
        bytes,
        device: dev,
        attachment,
        whole: name.into(),
        partition: child.into(),
        mount,
        port: text(&whole, "DeviceTreePath")?.into(),
        layout,
    };
    target.id = target.attachment_id(attachment)?;
    Ok(Disk {
        target,
        free: int(&volume, "FreeSpace")?,
        cluster: int(&volume, "VolumeAllocationBlockSize")?,
    })
}
fn discover() -> Result<Vec<Result<Disk>>> {
    let list = plist(
        "/usr/sbin/diskutil",
        &["list", "-plist", "external", "physical"],
    )?;
    let io = plist(
        "/usr/sbin/ioreg",
        &["-r", "-c", "IOMedia", "-a", "-l", "-w0"],
    )?;
    Ok(items(get(&list, "AllDisksAndPartitions")?)?
        .iter()
        .map(|entry| disk(entry, &io))
        .collect())
}
fn resolve(id: &str) -> Result<Disk> {
    let mut all = discover()?
        .into_iter()
        .flatten()
        .filter(|d| d.target.id == id);
    let disk = all.next().context("REPLACED: refresh USB devices")?;
    ensure!(all.next().is_none(), "Ambiguous USB identity");
    Ok(disk)
}
pub fn devices() -> Vec<Value> {
    devices_for(None)
}
pub fn devices_for(source: Option<&Path>) -> Vec<Value> {
    let protected = source.and_then(|p| p.metadata().ok()).map(|m| m.dev());
    discover()
        .unwrap_or_else(|e| vec![Err(e)])
        .into_iter()
        .map(|r| match r {
            Ok(Disk { target: t, .. }) if Some(t.device) == protected => {
                json!({"model":t.model,"volume":t.volume,
               "eligible":false,"reason":"Holds the source. Protected."})
            }
            Ok(Disk {
                target: t, free, ..
            }) => {
                json!({"id":t.id,"model":t.model,"volume":t.volume,"capacity":t.bytes,"free":free,
           "eligible":true,"reason":"Mounted FAT32 • Windows Setup only"})
            }
            Err(e) => json!({"model":"External storage","eligible":false,"reason":e.to_string()}),
        })
        .collect()
}

// The WebView and CLI cannot supply the answer. Values are arguments, never
// executable AppleScript text. Default focus, escape and timeout all cancel.
fn confirm(
    t: &Target,
    media: &Media,
    conflicting: &[String],
    digest: &str,
    reconnected: bool,
) -> Result<()> {
    let conflicts = if conflicting.is_empty() {
        "none".to_string()
    } else {
        conflicting.join(", ")
    };
    let notice = if reconnected {
        "Reconnected USB. Review this new attachment.\n"
    } else {
        ""
    };
    let message=format!("{notice}Create Windows Setup on {}?\n{} • USB • {} bytes\nAttachment {}\n\n{} files, {} bytes. Existing items moved to backup — {}. The new files replace the boot menu. Other files stay on this volume.\n\nPlan {} • Read-back follows the write.",
        t.volume,t.model,t.bytes,t.id,media.files.len(),media.bytes,conflicts,&digest[..16]);
    let result=Command::new("/usr/bin/osascript").args(["-e",r#"on run args
set resultDialog to display dialog (item 1 of args) with title "bitPour • Confirm USB" buttons {"Cancel", "Create Windows USB"} default button "Cancel" cancel button "Cancel" with icon caution giving up after 90
if gave up of resultDialog then return "cancel"
return button returned of resultDialog
end run"#,&message]).output()?;
    ensure!(
        result.status.success() && result.stdout == b"Create Windows USB\n",
        "CANCELLED: no local USB confirmation"
    );
    Ok(())
}

pub fn install(input: &Path, id: &str, root: &Path, job: &Job) -> Result<Value> {
    run_install(input, id, root, job, None)
}

pub fn activate(
    input: &Path,
    id: &str,
    root: &Path,
    job: &Job,
    previous: Activation<'_>,
) -> Result<Value> {
    run_install(input, id, root, job, Some(previous))
}

fn run_install(
    input: &Path,
    id: &str,
    root: &Path,
    job: &Job,
    previous: Option<Activation<'_>>,
) -> Result<Value> {
    let disk = resolve(id)?;
    let t = disk.target;
    ensure!(
        input.symlink_metadata()?.dev() != t.device,
        "PROTECTED: source on target"
    );
    let ancestor = root
        .ancestors()
        .find(|p| p.exists())
        .unwrap_or(Path::new("."));
    ensure!(
        ancestor.metadata()?.dev() != t.device,
        "PROTECTED: receipt or staging storage on target"
    );
    let run = private_run(root)?;
    ensure!(
        run.metadata()?.dev() != t.device,
        "PROTECTED: work folder on target"
    );
    let lock = create(&run.join("active"))?;
    fs2::FileExt::try_lock_exclusive(&lock)?;
    let op = run.file_name().unwrap().to_string_lossy().into_owned();
    let mut receipt = json!({"schema":1,"operation_id":op,"build":VERSION,"operation":"Create Windows USB","target":t.id,
        "capacity":t.bytes,"sector":512,"volume_sha256":t.volume_binding()?,"boot_witnessed":false,"ejected":false,
        "method":"FAT32 file sync, reopen with F_NOCACHE and compare every SHA-256. Controller cache may apply.",
        "outcome":"Interrupted","may_be_incomplete":true,"write_complete":false,"read_back_verified":false});
    save(&run, "pending.json", &receipt)?;
    let start = Instant::now();
    let mut rec = Record::default();
    let result = (|| -> Result<()> {
        let reconnected = previous.is_some_and(|p| p.reconnected);
        let original = if let Some(prior) = previous {
            let original = report(root, prior.previous)?;
            prior.check(&t, &original)?;
            receipt["staged_by"] = json!(prior.previous);
            receipt["reconnected"] = json!(reconnected);
            Some(original)
        } else {
            None
        };
        let scratch = tempfile::tempdir_in(&run)?;
        let (files, setup) = installer::prepare(input, scratch.path(), None, job)?;
        let media = Media::read(files, t.device, job)?;
        let stage = format!(
            "BITPOUR-STAGE-{}",
            previous.map_or(op.as_str(), |p| p.previous)
        );
        let needed = if let Some(original) = original {
            super::identity::check_source(&original, media.bytes, &media.hashes)?;
            staged_tree(&t.mount.join(&stage), &media)?;
            0
        } else {
            media.space(disk.free, disk.cluster)?
        };
        let (layout, old) = existing(&t.mount, previous.map(|_| stage.as_str()))?;
        let conflicts: Vec<_> = media
            .roots
            .iter()
            .filter(|k| old.contains(*k))
            .cloned()
            .collect();
        let digest = hash(&serde_json::to_vec(&(
            &t,
            &layout,
            &media.hashes,
            needed,
            &setup,
            &op,
            &stage,
            reconnected,
        ))?);
        receipt["plan_sha256"] = json!(digest);
        receipt["setup"] = json!(setup);
        receipt["manifest"] = json!(media.hashes);
        receipt["required_free"] = json!(needed);
        receipt["backup"] = json!(format!("BITPOUR-PREVIOUS-{op}"));
        receipt["conflicts"] = json!(conflicts);
        save(&run, "review.json", &receipt)?;
        job.check()?;
        let issued = Instant::now();
        job.progress("Confirm in the macOS dialog", 0, 1, Instant::now())?;
        confirm(&t, &media, &conflicts, &digest, reconnected)?;
        ensure!(
            issued.elapsed() < Duration::from_secs(100),
            "STALE: review again"
        );
        let current = resolve(&t.id)?;
        ensure!(current.target == t, "REPLACED");
        if previous.is_none() {
            media.space(current.free, current.cluster)?;
        }
        let dir = Directory::pin(&t.mount, t.device)?;
        let claim = claim::Claim::new(&t.whole)?;
        let validate = |staged: bool| -> Result<()> {
            let fresh = resolve(&t.id)?;
            ensure!(
                fresh.target == t && claim.held(),
                "REPLACED: lost attachment or claim"
            );
            if !staged {
                media.space(fresh.free, fresh.cluster)?;
            }
            if staged {
                staged_tree(&t.mount.join(&stage), &media)?;
            }
            ensure!(
                existing(&t.mount, staged.then_some(stage.as_str()))?.0 == layout,
                "CHANGED: volume contents changed"
            );
            Ok(())
        };
        let transfer = Transfer {
            media: &media,
            dir: &dir,
            old: &old,
            id: &op,
            validate: &validate,
        };
        if previous.is_some() {
            validate(true)?;
            rec.staged = true;
            rec.written = media.bytes;
            transfer.activate(job, &mut rec, &stage)?;
        } else {
            transfer.run(job, &mut rec)?;
        }
        ensure!(
            resolve(&t.id)?.target == t && claim.held(),
            "LOST: verify the attachment before using it"
        );
        Ok(())
    })();
    receipt
        .as_object_mut()
        .unwrap()
        .extend(serde_json::to_value(&rec)?.as_object().unwrap().clone());
    receipt["elapsed_ms"] = json!(start.elapsed().as_millis());
    receipt["may_be_incomplete"] = json!(rec.staged && !rec.read_back_verified);
    receipt["outcome"] = match result {
        Ok(()) => json!("Verified"),
        Err(e) => {
            let msg = e.to_string();
            receipt["error"] = json!(msg);
            if msg.starts_with("CANCELLED") {
                json!("Cancelled")
            } else if rec.staged {
                json!("Failed")
            } else {
                json!("Refused")
            }
        }
    };
    save(&run, "receipt.json", &receipt)?;
    Ok(receipt)
}
