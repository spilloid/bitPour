//! Windows Setup on an existing, dedicated FAT32 volume. File operations
//! only. No formatting, device-node writes, privilege escalation or resume.
use super::*;
use installer::Files;
use std::{
    collections::{BTreeMap, BTreeSet},
    os::unix::fs::MetadataExt,
};
mod directory;
use directory::Directory;
#[cfg(target_os = "macos")]
mod mac;
#[cfg(target_os = "macos")]
pub use mac::{devices, devices_for, install};

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[cfg(target_os = "macos")]
struct Target {
    id: String,
    model: String,
    volume: String,
    bytes: u64,
    device: u64,
    attachment: u64,
    whole: String,
    partition: String,
    mount: PathBuf,
    layout: String,
}
struct Media {
    files: Files,
    hashes: BTreeMap<String, String>,
    roots: Vec<String>,
    bytes: u64,
}

fn allowed(k: &str) -> bool {
    matches!(k, "setup.exe" | "bootmgr" | "bootmgr.efi" | "autorun.inf")
        || ["efi/", "boot/", "support/", "sources/", "fonts/"]
            .iter()
            .any(|s| k.starts_with(s))
}

fn signature(files: &Files) -> Result<()> {
    for key in [
        "setup.exe",
        "efi/boot/bootx64.efi",
        "efi/microsoft/boot/bcd",
        "bootmgr.efi",
        "sources/boot.wim",
    ] {
        let (path, n) = files
            .get(key)
            .context("SETUP: need complete Windows x64 UEFI media")?;
        let mut f = regular(path)?;
        let mut h = [0; 8];
        f.read_exact(&mut h)?;
        ensure!(
            *n >= 512
                && match key {
                    "sources/boot.wim" => h == *b"MSWIM\0\0\0",
                    "efi/microsoft/boot/bcd" => &h[..4] == b"regf",
                    _ => &h[..2] == b"MZ",
                },
            "SETUP: invalid Windows boot file"
        );
    }
    Ok(())
}

fn digest_stream(
    f: &mut File,
    len: u64,
    job: &Job,
    phase: &'static str,
    base: u64,
    total: u64,
    start: Instant,
) -> Result<String> {
    let mut sha = Sha256::new();
    let mut buf = vec![0; BLOCK];
    let mut pos = 0u64;
    while pos < len {
        job.check()?;
        let n = (len - pos).min(BLOCK as u64) as usize;
        f.read_exact(&mut buf[..n])?;
        sha.update(&buf[..n]);
        pos += n as u64;
        if pos.is_multiple_of(16 * BLOCK as u64) || pos == len {
            job.progress(phase, base + pos, total, start)?;
        }
    }
    ensure!(f.read(&mut [0])? == 0, "CHANGED: unexpected length");
    Ok(format!("{:x}", sha.finalize()))
}
impl Media {
    fn read(files: Files, target_dev: u64, job: &Job) -> Result<Self> {
        ensure!(
            files
                .keys()
                .all(|k| allowed(k) && !k.starts_with("sources/$oem$/")),
            "SETUP: use a clean, dedicated Windows Setup folder"
        );
        signature(&files)?;
        let bytes = files.values().map(|p| p.1).sum::<u64>();
        let mut roots = BTreeSet::new();
        let mut hashes = BTreeMap::new();
        let mut pos = 0;
        let start = Instant::now();
        for (key, (path, len)) in &files {
            let mut f = regular(path)?;
            ensure!(
                f.metadata()?.dev() != target_dev,
                "PROTECTED: source on target"
            );
            let sha = digest_stream(&mut f, *len, job, "Checking source", pos, bytes, start)?;
            hashes.insert(key.clone(), sha);
            pos += len;
            roots.insert(key.split('/').next().unwrap().to_owned());
        }
        let mut roots: Vec<_> = roots.into_iter().collect();
        roots.sort_by_key(|s| s == "efi");
        Ok(Self {
            files,
            hashes,
            roots,
            bytes,
        })
    }
    fn space(&self, free: u64, cluster: u64) -> Result<u64> {
        ensure!(
            cluster.is_power_of_two() && (512..=65536).contains(&cluster),
            "Unknown FAT allocation size"
        );
        let required = self
            .files
            .values()
            .map(|(_, n)| n.next_multiple_of(cluster) + cluster)
            .sum::<u64>()
            + 64 * 1024 * 1024;
        ensure!(
            free >= required,
            "TOO_SMALL: need {required} bytes free, found {free}"
        );
        Ok(required)
    }
}

fn existing(root: &Path, ignore: Option<&str>) -> Result<(String, BTreeSet<String>)> {
    let mut entries = BTreeMap::new();
    for file in fs::read_dir(root)? {
        let file = file?;
        let k = file
            .file_name()
            .into_string()
            .map_err(|_| anyhow::anyhow!("Invalid target name"))?
            .to_ascii_lowercase();
        if ignore.is_some_and(|i| i.eq_ignore_ascii_case(&k)) {
            continue;
        }
        if matches!(
            k.as_str(),
            ".fseventsd" | ".spotlight-v100" | ".trashes" | "system volume information"
        ) {
            continue;
        }
        ensure!(
            !matches!(
                k.as_str(),
                "autounattend.xml" | "unattend.xml" | "$winpedriver$" | "bootmgr.exe"
            ) && !k.starts_with("bitpour-stage-"),
            "PROTECTED: unattended setup, driver folder or previous staging area detected"
        );
        let m = file.path().symlink_metadata()?;
        ensure!(
            entries
                .insert(k, (m.ino(), m.len(), m.mtime(), m.is_dir()))
                .is_none()
                && !m.is_symlink(),
            "Ambiguous target layout"
        );
    }
    Ok((
        hash(&serde_json::to_vec(&entries)?),
        entries.into_keys().collect(),
    ))
}

#[derive(Default, Serialize)]
struct Record {
    written: u64,
    checked: u64,
    write_complete: bool,
    read_back_verified: bool,
    moved: Vec<String>,
    activated: Vec<String>,
    staged: bool,
    write_ms: u128,
    verify_ms: u128,
    staged_verify_ms: u128,
}
fn verify(media: &Media, dir: &Directory, job: &Job, phase: &'static str) -> Result<u64> {
    let mut checked = 0;
    let start = Instant::now();
    for (k, (_, n)) in &media.files {
        let mut f = dir.member(k, false, &mut BTreeSet::new())?;
        let sha = digest_stream(&mut f, *n, job, phase, checked, media.bytes, start)?;
        ensure!(sha == media.hashes[k], "MISMATCH: {phase} failed on {k}");
        checked += n;
    }
    Ok(checked)
}
struct Transfer<'a> {
    media: &'a Media,
    dir: &'a Directory,
    old: &'a BTreeSet<String>,
    id: &'a str,
    validate: &'a dyn Fn(bool) -> Result<()>,
}
impl Transfer<'_> {
    fn run(&self, job: &Job, rec: &mut Record) -> Result<()> {
        let media = self.media;
        let dir = self.dir;
        let stage_name = format!("BITPOUR-STAGE-{}", self.id);
        let backup_name = format!("BITPOUR-PREVIOUS-{}", self.id);
        job.check()?;
        (self.validate)(false)?;
        let stage = dir.child(&stage_name, true)?;
        rec.staged = true;
        let mut dirs = BTreeSet::new();
        let mut buf = vec![0; BLOCK];
        let start = Instant::now();
        for (k, (path, len)) in &media.files {
            job.check()?;
            let mut src = regular(path)?;
            let mut dst = stage.member(k, true, &mut dirs)?;
            let mut h = Sha256::new();
            let mut left = *len;
            while left > 0 {
                job.check()?;
                let n = left.min(BLOCK as u64) as usize;
                src.read_exact(&mut buf[..n])?;
                h.update(&buf[..n]);
                dst.write_all(&buf[..n])?;
                rec.written += n as u64;
                left -= n as u64;
                if left == 0 || (*len - left).is_multiple_of(4 * BLOCK as u64) {
                    job.progress("Writing USB", rec.written, media.bytes, start)?;
                }
            }
            ensure!(
                src.read(&mut [0])? == 0 && format!("{:x}", h.finalize()) == media.hashes[k],
                "CHANGED: source content changed during copy"
            );
            dst.sync_all()?;
        }
        stage.flush()?;
        rec.write_ms = start.elapsed().as_millis();
        let staged_at = Instant::now();
        verify(media, &stage, job, "Checking staged files")?;
        rec.staged_verify_ms = staged_at.elapsed().as_millis();
        job.check()?;
        (self.validate)(true)?;
        job.progress(
            "Activating installer",
            0,
            media.roots.len() as u64,
            Instant::now(),
        )?;
        let backup = dir.child(&backup_name, true)?;
        for k in media.roots.iter().rev().filter(|k| self.old.contains(*k)) {
            job.check()?;
            dir.move_item(k, &backup)?;
            rec.moved.push(k.clone());
        }
        backup.flush()?;
        for k in &media.roots {
            job.check()?;
            stage.move_item(k, dir)?;
            rec.activated.push(k.clone());
        }
        dir.remove_empty(&stage_name)?;
        dir.flush()?;
        rec.write_complete = true;
        let start = Instant::now();
        rec.checked = verify(media, dir, job, "Reading back USB")?;
        rec.verify_ms = start.elapsed().as_millis();
        rec.read_back_verified = rec.checked == media.bytes;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;
    #[test]
    fn directory_boundary() -> Result<()> {
        let t = tempfile::tempdir()?;
        let path = t.path();
        let dev = path.metadata()?.dev();
        let d = Directory::pin(path, dev)?;
        assert!(Directory::pin(path, dev + 1).is_err());
        for name in [".", "..", "../escape", "/tmp"] {
            assert!(d.child(name, true).is_err())
        }
        symlink("/tmp", path.join("escape"))?;
        assert!(d.child("escape", false).is_err());
        assert!(existing(path, None).is_err());
        let other = d.child("new", true)?;
        fs::write(path.join("old"), b"first")?;
        fs::write(path.join("new/old"), b"second")?;
        assert!(d.move_item("old", &other).is_err());
        assert_eq!(fs::read(path.join("new/old"))?, b"second");
        Ok(())
    }
    #[test]
    fn mounted_files() -> Result<()> {
        let t = tempfile::tempdir()?;
        let path = t.path();
        let media_dir = path.join("fat");
        fs::create_dir_all(media_dir.join("efi"))?;
        fs::write(media_dir.join("efi/old"), b"saved")?;
        fs::write(media_dir.join("keep"), b"untouched")?;
        let (layout, old) = existing(&media_dir, None)?;
        let dev = path.metadata()?.dev();
        let dir = Directory::pin(&media_dir, dev)?;
        let mut files = Files::new();
        for key in [
            "setup.exe",
            "efi/boot/bootx64.efi",
            "sources/boot.wim",
            "bootmgr.efi",
            "efi/microsoft/boot/bcd",
            "sources/install.swm",
        ] {
            let mut data = vec![0u8; 4096];
            let magic: &[u8] = if key.ends_with("wim") {
                b"MSWIM\0\0\0"
            } else if key.ends_with("bcd") {
                b"regf"
            } else {
                b"MZ"
            };
            data[..magic.len()].copy_from_slice(magic);
            let file = path.join(key.replace('/', "-"));
            fs::write(&file, data)?;
            files.insert(key.into(), (file, 4096));
        }
        let job = Job {
            cancel: &AtomicBool::new(false),
            notify: &|_| {},
        };
        assert!(Media::read(files.clone(), dev, &job).is_err());
        let media = Media::read(files, dev + 1, &job)?;
        let n = media.space(u64::MAX, 4096)?;
        assert!(media.space(n - 1, 4096).is_err());
        assert_eq!(media.space(n, 4096)?, n);
        let validate = |staged: bool| -> Result<()> {
            ensure!(
                existing(&media_dir, staged.then_some("BITPOUR-STAGE-test"))?.0 == layout,
                "stale"
            );
            Ok(())
        };
        let mut tx = Transfer {
            media: &media,
            dir: &dir,
            old: &old,
            id: "test",
            validate: &validate,
        };
        job.cancel.store(true, Ordering::Relaxed);
        assert!(tx.run(&job, &mut Record::default()).is_err());
        job.cancel.store(false, Ordering::Relaxed);
        tx.validate = &|_| bail!("replaced");
        assert!(tx.run(&job, &mut Record::default()).is_err());
        assert_eq!(existing(&media_dir, None)?.0, layout);
        tx.validate = &validate;
        fs::write(media_dir.join("autounattend.xml"), b"unknown")?;
        assert!(tx.run(&job, &mut Record::default()).is_err());
        fs::remove_file(media_dir.join("autounattend.xml"))?;
        assert_eq!(existing(&media_dir, None)?.0, layout);
        let mut record = Record::default();
        tx.run(&job, &mut record)?;
        assert!(record.read_back_verified);
        assert_eq!(record.activated.last().unwrap(), "efi");
        assert_eq!(
            fs::read(media_dir.join("BITPOUR-PREVIOUS-test/efi/old"))?,
            b"saved"
        );
        assert_eq!(fs::read(media_dir.join("keep"))?, b"untouched");
        fs::write(media_dir.join("setup.exe"), [42; 4096])?;
        assert!(verify(&media, &dir, &job, "Fault").is_err());
        Ok(())
    }
}
