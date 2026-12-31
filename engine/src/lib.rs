pub mod apple;
mod image;
pub mod installer;
pub mod native;
use anyhow::{bail, ensure, Context, Result};
pub use image::{Image, Source};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, Metadata, OpenOptions},
    io::{self, Read, Seek, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const BLOCK: usize = 1024 * 1024;
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const COMMANDS: &[&str] = &[
    "devices",
    "inspect",
    "plan",
    "write",
    "verify",
    "receipt",
    "doctor",
    "mcp",
    #[cfg(target_os = "macos")]
    "windows-usb",
    #[cfg(target_os = "macos")]
    "windows-activate",
    "windows-check",
    "windows-plan",
    "windows-build",
    "mac-plan",
];
pub fn hash(buf: &[u8]) -> String {
    format!("{:x}", Sha256::digest(buf))
}
pub fn digest_file(f: &mut File) -> Result<String> {
    f.rewind()?;
    let mut h = Sha256::new();
    let mut buf = vec![0; BLOCK];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(format!("{:x}", h.finalize()))
}

fn checked(m: &Metadata) -> Result<()> {
    ensure!(
        m.is_file() && !m.is_symlink(),
        "UNSAFE_PATH: regular files only"
    );
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        ensure!(m.file_attributes() & 0x400 == 0, "REPARSE: refused");
    }
    Ok(())
}
pub fn regular(p: &Path) -> Result<File> {
    checked(&p.symlink_metadata()?)?;
    let mut o = OpenOptions::new();
    o.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        o.custom_flags(0x00200000);
    }
    let f = o.open(p)?;
    checked(&f.metadata()?)?;
    Ok(f)
}
fn identity(m: &Metadata) -> Result<String> {
    checked(m)?;
    #[cfg(unix)]
    let token = {
        use std::os::unix::fs::MetadataExt;
        format!(
            "{}-{}-{}-{}-{}",
            m.dev(),
            m.ino(),
            m.ctime(),
            m.ctime_nsec(),
            m.len()
        )
    };
    #[cfg(not(unix))]
    let token = format!("{:?}-{:?}-{}", m.created()?, m.modified()?, m.len());
    Ok(hash(token.as_bytes())[..20].into())
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Plan {
    pub source: Image,
    pub host: String,
    pub operation: String,
    pub target: String,
    pub capacity: u64,
    pub sector: u32,
    pub range: [u64; 2],
    pub blocked: Option<String>,
}
impl Plan {
    pub fn new(source: &Image, capacity: u64, sector: u32) -> Self {
        let blocked = if capacity < source.logical {
            Some(format!(
                "TOO_SMALL: This disk is {} bytes too small. Choose at least {} bytes.",
                source.logical - capacity,
                source.logical
            ))
        } else if !matches!(sector, 512 | 4096)
            || !source.logical.is_multiple_of(sector as u64)
            || !capacity.is_multiple_of(sector as u64)
        {
            Some("ALIGNMENT: use compatible whole sectors".into())
        } else if sector != 512 && source.format != "Raw disk" {
            Some("GEOMETRY: this format requires 512 byte sectors".into())
        } else if capacity > 512 * 1024 * 1024 * 1024 {
            Some("SIZE: exceeds test disk limit".into())
        } else {
            None
        };
        Self {
            source: source.clone(),
            host: std::env::consts::OS.into(),
            operation: "Restore and verify".into(),
            target: "New private test disk · A5 fill".into(),
            capacity,
            sector,
            range: [0, source.logical],
            blocked,
        }
    }
    pub fn digest(&self) -> String {
        hash(&serde_json::to_vec(self).unwrap())
    }
}
pub struct Review {
    source: Source,
    plan: Plan,
    issued: Instant,
}
impl Review {
    pub fn new(source: Source, capacity: Option<u64>, sector: u32) -> Self {
        let plan = Plan::new(
            &source.image,
            capacity.unwrap_or(source.image.logical),
            sector,
        );
        Self {
            source,
            plan,
            issued: Instant::now(),
        }
    }
    pub fn plan(&self) -> &Plan {
        &self.plan
    }
    fn approved(self, approval: &str) -> Result<Source> {
        if let Some(msg) = self.plan.blocked {
            bail!("{msg}")
        }
        ensure!(
            self.issued.elapsed() < Duration::from_secs(300) && self.plan.digest() == approval,
            "STALE: review this plan again"
        );
        self.source.reopen()
    }
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Receipt {
    pub schema: u8,
    pub build: String,
    pub operation_id: String,
    pub started: u64,
    pub plan: Plan,
    pub plan_sha256: String,
    pub outcome: String,
    pub error: Option<String>,
    pub written: u64,
    pub checked: u64,
    pub failed_range: Option<[u64; 2]>,
    pub write_complete: bool,
    pub read_back_verified: bool,
    pub boot_witnessed: bool,
    pub may_be_incomplete: bool,
    pub logical_sha256: String,
    pub target_sha256: String,
    pub write_ms: u128,
    pub verify_ms: u128,
    pub elapsed_ms: u128,
    pub method: String,
}
impl Receipt {
    fn new(id: &str, plan: Plan) -> Self {
        Self{schema:1,build:VERSION.into(),operation_id:id.into(),started:SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs(),plan_sha256:plan.digest(),plan,outcome:"Interrupted".into(),error:Some("Job stopped without a final record. Discard the test output.".into()),written:0,checked:0,failed_range:None,write_complete:false,read_back_verified:false,boot_witnessed:false,may_be_incomplete:true,logical_sha256:String::new(),target_sha256:String::new(),write_ms:0,verify_ms:0,elapsed_ms:0,method:"SHA-256 of decoded stream and buffered read-back after sync_all. OS and device caches may apply.".into()}
    }
}
#[derive(Serialize, Clone)]
pub struct Progress {
    pub phase: &'static str,
    pub bytes: u64,
    pub total: u64,
    pub elapsed: f64,
    pub rate: f64,
    pub eta: Option<f64>,
}
pub struct Job<'a> {
    pub cancel: &'a AtomicBool,
    pub notify: &'a dyn Fn(Progress),
}
impl Job<'_> {
    fn progress(&self, phase: &'static str, n: u64, total: u64, start: Instant) -> Result<()> {
        let t = start.elapsed().as_secs_f64();
        let rate = n as f64 / t.max(0.001);
        (self.notify)(Progress {
            phase,
            bytes: n,
            total,
            elapsed: t,
            rate,
            eta: (t > 0.6 && n > 0).then(|| (total - n) as f64 / rate),
        });
        self.check()
    }
    fn check(&self) -> Result<()> {
        ensure!(
            !self.cancel.load(Ordering::Acquire),
            "CANCELLED: discard the incomplete output"
        );
        Ok(())
    }
}

pub fn private_run(root: &Path) -> Result<PathBuf> {
    fs::create_dir_all(root)?;
    ensure!(
        root.symlink_metadata()?.is_dir(),
        "ROOT: choose a private folder"
    );
    let dir = tempfile::Builder::new()
        .prefix("bp-")
        .rand_bytes(18)
        .tempdir_in(root)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o700))?;
    }
    Ok(dir.keep())
}
pub fn create(path: &Path) -> Result<File> {
    let mut o = OpenOptions::new();
    o.create_new(true).read(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600).custom_flags(libc::O_NOFOLLOW);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        o.custom_flags(0x00200000).share_mode(1);
    }
    let f = o.open(path)?;
    checked(&f.metadata()?)?;
    Ok(f)
}
fn save(dir: &Path, name: &str, r: &impl Serialize) -> Result<()> {
    let mut f = tempfile::NamedTempFile::new_in(dir)?;
    serde_json::to_writer_pretty(&mut f, r)?;
    f.as_file().sync_all()?;
    f.persist_noclobber(dir.join(name))?;
    #[cfg(unix)]
    File::open(dir)?.sync_all()?;
    Ok(())
}
pub fn receipt(root: &Path, id: &str) -> Result<Receipt> {
    Ok(serde_json::from_value(report(root, id)?)?)
}
pub fn report(root: &Path, id: &str) -> Result<serde_json::Value> {
    ensure!(
        id.starts_with("bp-")
            && id.len() == 21
            && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'),
        "ID: invalid job"
    );
    let dir = root.join(id);
    ensure!(dir.symlink_metadata()?.is_dir(), "ID: invalid directory");
    let path = dir.join("receipt.json");
    let f = if path.try_exists()? {
        regular(&path)?
    } else {
        let lock = regular(&dir.join("active"))?;
        fs2::FileExt::try_lock_shared(&lock).context("ACTIVE: still running")?;
        regular(&dir.join("pending.json"))?
    };
    let r: serde_json::Value = serde_json::from_reader(f.take(8 * 1024 * 1024))?;
    ensure!(
        r["schema"] == 1 && r["operation_id"] == id,
        "ID: mismatched receipt"
    );
    Ok(r)
}
pub fn monitor(root: &Path) -> Vec<serde_json::Value> {
    fs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let id = entry.file_name().to_str()?.to_owned();
            if !entry.path().join("active").is_file() {
                return None;
            }
            let status = match report(root, &id) {
                Ok(r) => r["outcome"].as_str()?.to_owned(),
                Err(e) if e.to_string().starts_with("ACTIVE") => "Running".into(),
                _ => return None,
            };
            Some(serde_json::json!({"operation_id":id,"status":status}))
        })
        .take(128)
        .collect()
}
pub fn interrupted(root: &Path) -> Vec<String> {
    fs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let id = entry.file_name().to_str()?.to_owned();
            if entry.path().join("receipt.json").exists() {
                return None;
            }
            report(root, &id)
                .ok()
                .filter(|r| r["outcome"] == "Interrupted")
                .map(|_| id)
        })
        .collect()
}

trait Disk: Read + Write + Seek {
    fn sync(&mut self) -> io::Result<()>;
}
impl Disk for File {
    fn sync(&mut self) -> io::Result<()> {
        self.sync_all()?;
        #[cfg(target_os = "linux")]
        {
            use std::os::fd::AsRawFd;
            // SAFETY: advisory only, on the same live handle. The kernel may ignore this hint.
            unsafe {
                libc::posix_fadvise(self.as_raw_fd(), 0, 0, libc::POSIX_FADV_DONTNEED);
            }
        }
        Ok(())
    }
}
fn compare(
    src: &mut Source,
    out: &mut impl Disk,
    r: &mut Receipt,
    job: &Job,
    expected: Option<String>,
) -> Result<()> {
    let begin = Instant::now();
    out.rewind()?;
    let mut hash = Sha256::new();
    let mut logical = Sha256::new();
    let mut buf = vec![0; BLOCK];
    let mut reference = vec![0; BLOCK];
    let total = src.image.logical;
    job.progress("Verifying", 0, total, begin)?;
    while r.checked < total {
        let n = (total - r.checked).min(BLOCK as u64) as usize;
        out.read_exact(&mut buf[..n])?;
        src.chunk(r.checked, &mut reference[..n])?;
        hash.update(&buf[..n]);
        // During a restore we already hashed the exact decoded write stream.
        // Keep byte comparison for localization without hashing that source twice.
        if expected.is_none() {
            logical.update(&reference[..n]);
        }
        if r.failed_range.is_none() && buf[..n] != reference[..n] {
            let pos = r.checked
                + buf[..n]
                    .iter()
                    .zip(&reference)
                    .position(|(a, b)| a != b)
                    .unwrap() as u64;
            r.failed_range = Some([pos, pos + 1]);
        }
        r.checked += n as u64;
        r.verify_ms = begin.elapsed().as_millis();
        job.progress("Verifying", r.checked, total, begin)?;
    }
    r.target_sha256 = format!("{:x}", hash.finalize());
    r.logical_sha256 = expected.unwrap_or_else(|| format!("{:x}", logical.finalize()));
    src.check()?;
    ensure!(
        r.failed_range.is_none() && r.target_sha256 == r.logical_sha256,
        "MISMATCH: discard this output and check the source"
    );
    r.read_back_verified = true;
    Ok(())
}
fn stream(src: &mut Source, out: &mut impl Disk, r: &mut Receipt, job: &Job) -> Result<()> {
    let start = Instant::now();
    let total = src.image.logical;
    let mut h = Sha256::new();
    let mut buf = vec![0; BLOCK];
    out.rewind()?;
    let work = (|| -> Result<()> {
        job.progress("Writing", 0, total, start)?;
        while r.written < total {
            let n = (total - r.written).min(BLOCK as u64) as usize;
            src.check()?;
            src.chunk(r.written, &mut buf[..n])?;
            h.update(&buf[..n]);
            let mut left = &buf[..n];
            while !left.is_empty() {
                job.check()?;
                let n = out.write(left)?;
                ensure!(n != 0, "SHORT_WRITE: disk stopped accepting data");
                r.written += n as u64;
                left = &left[n..];
            }
            job.progress("Writing", r.written, total, start)?;
        }
        Ok(())
    })();
    let flush = out.sync();
    r.write_ms = start.elapsed().as_millis();
    work?;
    flush?;
    r.write_complete = true;
    let expected = format!("{:x}", h.finalize());
    r.logical_sha256 = expected.clone();
    compare(src, out, r, job, Some(expected))
}

fn same(path: &Path, f: &File, cap: u64) -> Result<()> {
    let m = f.metadata()?;
    let current = path.symlink_metadata()?;
    ensure!(
        m.len() == cap && identity(&m)? == identity(&current)?,
        "SUBSTITUTION: target identity or size changed"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        ensure!(m.nlink() == 1, "LINK: multiple names for test output");
    }
    Ok(())
}
pub fn execute(
    review: Review,
    approval: &str,
    root: &Path,
    verify: Option<&Path>,
    job: &Job,
) -> Result<Receipt> {
    let dir = private_run(root)?;
    let lock = create(&dir.join("active"))?;
    fs2::FileExt::try_lock_exclusive(&lock)?;
    let mut plan = review.plan.clone();
    if verify.is_some() {
        plan.operation = "Verify existing file read-only".into();
        plan.target = "Comparison file".into();
    }
    let mut r = Receipt::new(dir.file_name().unwrap().to_str().unwrap(), plan);
    #[cfg(target_os = "linux")]
    if verify.is_none() {
        r.method
            .push_str(" Requested POSIX_FADV_DONTNEED before read-back.");
    }
    let start = Instant::now();
    save(&dir, "pending.json", &r)?;
    let mut started = false;
    let result = (|| -> Result<()> {
        let mut source = review.approved(approval)?;
        job.check()?;
        if let Some(path) = verify {
            let mut f = regular(path)?;
            same(path, &f, r.plan.capacity)?;
            ensure!(
                identity(&f.metadata()?)? != source.image.identity,
                "SAME_FILE: choose a distinct comparison file"
            );
            r.method = "Read-only SHA-256 and byte comparison against decoded source".into();
            started = true;
            compare(&mut source, &mut f, &mut r, job, None)?;
            return same(path, &f, r.plan.capacity);
        }
        let cap = r.plan.capacity;
        let path = dir.join("disk.img");
        let mut out = create(&path)?;
        fs2::FileExt::try_lock_exclusive(&out)?;
        started = true;
        let fill = vec![0xa5; BLOCK];
        let mut pos = 0;
        let prepare = Instant::now();
        while pos < cap {
            job.progress("Preparing", pos, cap, prepare)?;
            let n = (cap - pos).min(BLOCK as u64) as usize;
            out.write_all(&fill[..n])?;
            pos += n as u64;
        }
        same(&path, &out, cap)?;
        source.check()?;
        stream(&mut source, &mut out, &mut r, job)?;
        same(&path, &out, cap)?;
        Ok(())
    })();
    r.elapsed_ms = start.elapsed().as_millis();
    r.error = result.err().map(|e| e.to_string());
    r.outcome = match &r.error {
        None => "Verified",
        Some(e) if e.starts_with("CANCELLED") => "Cancelled",
        Some(_) if !started => "Refused",
        Some(_) => "Failed",
    }
    .into();
    if r.error.is_some() {
        r.read_back_verified = false
    }
    r.may_be_incomplete = started && verify.is_none() && !r.read_back_verified;
    save(&dir, "receipt.json", &r)?;
    Ok(r)
}
#[cfg(test)]
mod tests;

#[cfg(any(target_os = "macos", all(test, target_os = "linux")))]
pub mod usb;
