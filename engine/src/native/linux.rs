use crate::*;
use serde_json::{json, Value};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{FileTypeExt, MetadataExt, OpenOptionsExt};

fn field(dir: &Path, key: &str) -> Result<String> {
    Ok(fs::read_to_string(dir.join(key))?.trim().into())
}
fn usb(dir: &Path) -> Option<&Path> {
    dir.ancestors()
        .find(|p| p.join("idVendor").is_file() && p.join("idProduct").is_file())
}
pub fn all() -> Result<Vec<Value>> {
    let mut out = vec![];
    for entry in fs::read_dir("/sys/block")? {
        let path = entry?.path().canonicalize()?;
        let bus = usb(&path);
        let model = field(&path, "device/model")
            .unwrap_or_else(|_| path.file_name().unwrap().to_string_lossy().into());
        let reason = if field(&path, "ro").as_deref().ok() != Some("0") {
            "Read-only or unknown access"
        } else if bus.is_none() {
            "Internal or unresolved storage"
        } else if !blank_layout(&path).unwrap_or(false) {
            "Partitions or dependent storage present"
        } else {
            "Hardware approval and isolation unavailable"
        };
        let suffix = bus.and_then(|b| field(b, "serial").ok()).map(|s| {
            s.chars()
                .rev()
                .take(4)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect::<String>()
        });
        out.push(json!({"model":model,"serial_suffix":suffix,"capacity":field(&path,"size").ok().and_then(|v|v.parse::<u64>().ok()).and_then(|v|v.checked_mul(512)),
            "bus":if bus.is_some(){"USB"}else{"Other"},"reason":reason,"eligible":false}));
    }
    Ok(out)
}
fn blank_layout(dir: &Path) -> Result<bool> {
    for key in ["holders", "slaves"] {
        if fs::read_dir(dir.join(key))?.next().is_some() {
            return Ok(false);
        }
    }
    for e in fs::read_dir(dir)? {
        let entry = e?;
        if entry.file_type()?.is_dir() && entry.path().join("partition").try_exists()? {
            return Ok(false);
        }
    }
    Ok(true)
}

// Native adapter for RAM-only Linux environments. No public host command calls this.
// Accept only whole USB disks of exactly the logical capacity. Require all mounted
// filesystems to be known memory/kernel filesystems, no swap and RAM-only mounts across namespaces.
fn isolated() -> Result<()> {
    ensure!(
        fs::read_to_string("/proc/swaps")?.lines().count() == 1,
        "SWAP"
    );
    let mut namespaces = std::collections::HashSet::new();
    for e in fs::read_dir("/proc")? {
        let e = e?;
        if e.file_name().to_string_lossy().parse::<u32>().is_ok() {
            let n = e.path().join("ns/mnt");
            match fs::read_link(&n) {
                Ok(other) => {
                    if namespaces.insert(other) {
                        check_mounts(&fs::read_to_string(e.path().join("mountinfo"))?)?
                    }
                }
                Err(err)
                    if err.kind() == io::ErrorKind::NotFound
                        && fs::read(e.path().join("cmdline"))?.is_empty() => {}
                Err(e) => return Err(e.into()),
            }
        }
    }
    check_mounts(&fs::read_to_string("/proc/self/mountinfo")?)
}
fn check_mounts(text: &str) -> Result<()> {
    ensure!(!text.is_empty(), "NAMESPACE: unresolved mounts");
    for line in text.lines() {
        let ty = line
            .split_once(" - ")
            .and_then(|(_, s)| s.split_whitespace().next());
        ensure!(
            matches!(
                ty,
                Some("rootfs" | "ramfs" | "tmpfs" | "proc" | "sysfs" | "devtmpfs")
            ),
            "UNRESOLVED: non-RAM filesystem"
        );
    }
    Ok(())
}

#[derive(PartialEq, Eq, Debug)]
pub struct Binding {
    path: PathBuf,
    bus: PathBuf,
    id: String,
    dev: u64,
    seq: u64,
    cap: u64,
    sector: u32,
    physical: u32,
}
impl Binding {
    pub fn resolve(serial: &str) -> Result<Self> {
        isolated()?;
        ensure!(!serial.is_empty(), "MISSING_ID");
        let mut found = None;
        for entry in fs::read_dir("/sys/block")? {
            let path = entry?.path().canonicalize()?;
            let Some(bus) = usb(&path) else { continue };
            if field(bus, "serial").ok().as_deref() != Some(serial) {
                continue;
            }
            ensure!(found.is_none(), "AMBIGUOUS");
            ensure!(blank_layout(&path)? && field(&path, "ro")? == "0", "BUSY");
            let cap = field(&path, "size")?
                .parse::<u64>()?
                .checked_mul(512)
                .context("SIZE")?;
            let dev = field(&path, "dev")?;
            let (major, minor) = dev.split_once(':').context("DEV")?;
            let token = format!(
                "{}:{}:{}:{}",
                field(bus, "idVendor")?,
                field(bus, "idProduct")?,
                field(&path, "device/model")?,
                serial
            );
            found = Some(Self {
                path: Path::new("/dev").join(path.file_name().context("DEV")?),
                bus: bus.into(),
                id: hash(token.as_bytes()),
                dev: libc::makedev(major.parse()?, minor.parse()?),
                seq: field(&path, "diskseq")?.parse()?,
                cap,
                sector: field(&path, "queue/logical_block_size")?.parse()?,
                physical: field(&path, "queue/physical_block_size")?.parse()?,
            });
        }
        found.context("MISSING: USB attachment not found")
    }
    fn check(&self, file: &File) -> Result<()> {
        let m = file.metadata()?;
        ensure!(
            m.file_type().is_block_device() && m.rdev() == self.dev,
            "DEVICE"
        );
        let mut bytes = 0u64;
        let mut seq = 0u64;
        let mut sector = 0u32;
        let mut physical = 0u32;
        let fd = file.as_raw_fd();
        // SAFETY: Linux BLKGETSIZE64, BLKGETDISKSEQ, BLKSSZGET and BLKPBSZGET
        // are output-only ioctls. Their buffers match the kernel UAPI sizes.
        let ok = unsafe {
            libc::ioctl(fd, 0x80081272u32 as _, &mut bytes) == 0
                && libc::ioctl(fd, 0x80081280u32 as _, &mut seq) == 0
                && libc::ioctl(fd, 0x1268, &mut sector) == 0
                && libc::ioctl(fd, 0x127b, &mut physical) == 0
        };
        ensure!(
            ok && (bytes, seq, sector, physical)
                == (self.cap, self.seq, self.sector, self.physical),
            "REPLACED: geometry or disk sequence changed"
        );
        Ok(())
    }
}
pub struct Approval {
    device: Binding,
    source: Source,
    created: Instant,
    serial: String,
}
impl Approval {
    pub fn stage(serial: &str, source: Source) -> Result<Self> {
        let device = Binding::resolve(serial)?;
        ensure!(
            device.sector == 512 && device.seq > 0 && device.cap == source.image.logical,
            "GEOMETRY"
        );
        Ok(Self {
            device,
            source,
            created: Instant::now(),
            serial: serial.into(),
        })
    }
    pub fn commit(self, job: &Job) -> Result<Receipt> {
        ensure!(self.created.elapsed() < Duration::from_secs(60), "STALE");
        let mut source = self.source.reopen()?;
        let d = self.device;
        let mut plan = Plan::new(&source.image, d.cap, d.sector);
        plan.target = hash(format!("{d:?}").as_bytes());
        let mut r = Receipt::new(&plan.target[..16], plan.clone());
        ensure!(d == Binding::resolve(&self.serial)?, "REPLACED");
        let mut f = OpenOptions::new()
            .read(true)
            .write(true)
            .custom_flags(libc::O_EXCL | libc::O_NOFOLLOW)
            .open(&d.path)?;
        d.check(&f)?;
        ensure!(d == Binding::resolve(&self.serial)?, "REPLACED");
        source.check()?;
        job.check()?;
        stream(&mut source, &mut f, &mut r, job)?;
        d.check(&f)?;
        r.outcome = "Verified".into();
        r.error = None;
        r.may_be_incomplete = false;
        Ok(r)
    }
}
