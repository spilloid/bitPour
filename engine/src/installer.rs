//! Construct UEFI Setup media only in a new private file. Stage transformations
//! before allocating the output and verify every file after closing FAT.
use super::*;
use fatfs::{FatType, FileSystem, FormatVolumeOptions, FsOptions};
use std::{
    collections::BTreeMap,
    io::SeekFrom,
    process::{Command, Stdio},
};
const MIB: u64 = 1048576;
const MAX: u64 = u32::MAX as u64;
const OFFSET: u64 = MIB;
pub(crate) type Files = BTreeMap<String, (PathBuf, u64)>;
#[derive(Serialize)]
pub struct Setup {
    pub architecture: String,
    pub payload: String,
    pub files: usize,
    pub bytes: u64,
    pub split: bool,
    pub existing_parts: usize,
    pub payload_check: String,
    pub target: String,
}
fn valid(name: &str) -> Result<()> {
    ensure!(
        name.len() <= 240
            && name.split('/').all(|s| !s.is_empty()
                && !s.ends_with(['.', ' '])
                && !s.starts_with(' ')
                && !s.contains(['\\', ':', '*', '?', '"', '<', '>', '|'])
                && s.is_ascii()
                && !s.chars().any(char::is_control)
                && !matches!(
                    s.split('.')
                        .next()
                        .unwrap_or("")
                        .to_ascii_lowercase()
                        .as_str(),
                    "aux" | "prn" | "con" | "nul"
                )
                && !["com", "lpt"]
                    .iter()
                    .any(|x| s.to_ascii_lowercase().starts_with(x)
                        && s.as_bytes().get(3).is_some_and(u8::is_ascii_digit))),
        "NAME: ambiguous or unsafe FAT path"
    );
    Ok(())
}
fn insert(files: &mut Files, key: String, p: PathBuf, len: u64) -> Result<()> {
    valid(&key)?;
    ensure!(
        files.len() < 20000
            && len <= 32 * 1024 * MIB
            && files.insert(key.to_ascii_lowercase(), (p, len)).is_none(),
        "LAYOUT: duplicate name or installer limit"
    );
    Ok(())
}
fn directory(p: &Path) -> Result<()> {
    ensure!(p.symlink_metadata()?.is_dir(), "LAYOUT: links refused");
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        ensure!(
            p.symlink_metadata()?.file_attributes() & 0x400 == 0,
            "REPARSE"
        );
    }
    Ok(())
}
fn tree(root: &Path, p: &Path, files: &mut Files) -> Result<()> {
    directory(p)?;
    for entry in fs::read_dir(p)? {
        let path = entry?.path();
        if root == p {
            let name = path
                .file_name()
                .unwrap()
                .to_string_lossy()
                .to_ascii_lowercase();
            if name.starts_with('.') || name == "system volume information" {
                continue;
            }
        }
        let key = path
            .strip_prefix(root)?
            .to_str()
            .context("NAME")?
            .replace(std::path::MAIN_SEPARATOR, "/");
        valid(&key)?;
        if path.symlink_metadata()?.is_dir() {
            tree(root, &path, files)?
        } else {
            let len = regular(&path)?.metadata()?.len();
            insert(files, key, path, len)?
        }
    }
    Ok(())
}
/// Read only the installed files named by a completed local receipt.
/// Extra content (including a preserved boot folder) is outside this verdict.
pub fn check_installed(
    root: &Path,
    id: &str,
    volume: &Path,
    job: &Job,
) -> Result<serde_json::Value> {
    let r = report(root, id)?;
    ensure!(
        matches!(
            r["operation"].as_str(),
            Some("Construct Windows Setup" | "Create Windows USB")
        ) && r["outcome"] == "Verified"
            && r["read_back_verified"] == true,
        "RECEIPT: choose a verified Windows job"
    );
    let manifest = r["manifest"]
        .as_object()
        .context("Missing Setup manifest")?;
    ensure!(
        !manifest.is_empty() && manifest.len() <= 20000,
        "Invalid manifest"
    );
    let total = r["written"].as_u64().context("Missing size")?;
    ensure!(
        total > 0 && total <= 64 * 1024 * MIB,
        "Invalid installed size"
    );
    directory(volume)?;
    let start = Instant::now();
    let mut checked = 0u64;
    let mut buf = vec![0; BLOCK];
    // FAT names are case-insensitive. An independent extraction onto a
    // case-sensitive filesystem can retain the original Microsoft casing.
    let mut dirs = BTreeMap::<PathBuf, BTreeMap<String, std::ffi::OsString>>::new();
    for (key, expected) in manifest {
        valid(key)?;
        let mut p = volume.to_path_buf();
        for c in key.split('/') {
            let entries = dirs.entry(p.clone());
            let names = match entries {
                std::collections::btree_map::Entry::Occupied(e) => e.into_mut(),
                std::collections::btree_map::Entry::Vacant(e) => {
                    directory(&p)?;
                    let mut names = BTreeMap::new();
                    for item in fs::read_dir(&p)? {
                        let os = item?.file_name();
                        let Some(name) = os.to_str().filter(|s| s.is_ascii()) else {
                            continue;
                        };
                        ensure!(
                            names.len() < 50000
                                && names.insert(name.to_ascii_lowercase(), os).is_none(),
                            "LAYOUT: unexpected directory size or ambiguous names"
                        );
                    }
                    e.insert(names)
                }
            };
            p.push(
                names
                    .get(&c.to_ascii_lowercase())
                    .with_context(|| format!("MISSING: {key}"))?,
            );
        }
        let mut f = regular(&p).with_context(|| format!("MISSING: {key}"))?;
        let mut h = Sha256::new();
        loop {
            job.check()?;
            let n = f.read(&mut buf)?;
            if n == 0 {
                break;
            }
            checked += n as u64;
            ensure!(checked <= total, "MISMATCH: extra data in {key}");
            h.update(&buf[..n]);
            job.progress("Rechecking installed files", checked, total, start)?;
        }
        ensure!(
            expected.as_str() == Some(&format!("{:x}", h.finalize())),
            "MISMATCH: {key}"
        );
    }
    ensure!(checked == total, "MISMATCH: installed byte count");
    Ok(
        serde_json::json!({"build":VERSION,"operation_id":id,"files":manifest.len(),"checked":checked,
        "outcome":"Verified","scope":"Listed files only","boot_witnessed":false}),
    )
}
fn tool(name: &str) -> Command {
    // Finder launches do not normally inherit Homebrew's search path.
    #[cfg(target_os = "macos")]
    for prefix in ["/opt/homebrew/bin", "/usr/local/bin"] {
        let path = Path::new(prefix).join(name);
        if path.is_file() {
            return Command::new(path);
        }
    }
    Command::new(name)
}
fn seven() -> Result<Command> {
    for bin in ["7zz", "7z"] {
        if tool(bin)
            .arg("i")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
        {
            return Ok(tool(bin));
        }
    }
    bail!("DEPENDENCY: install 7-Zip with ISO and UDF support")
}
fn index(input: &Path) -> Result<Files> {
    let mut list = Files::new();
    if input.symlink_metadata()?.is_dir() {
        tree(input, input, &mut list)?
    } else {
        let mut f = regular(input)?;
        f.seek(SeekFrom::Start(32768))?;
        let mut h = vec![0; 32768];
        f.read_exact(&mut h)?;
        ensure!(
            h.as_chunks::<2048>()
                .0
                .iter()
                .any(|d| matches!(&d[1..6], b"CD001" | b"BEA01" | b"NSR02" | b"NSR03")),
            "SETUP: expected ISO or UDF"
        );
        let mut child = seven()?
            .args(["l", "-slt", "-ba", "-sccUTF-8", "--"])
            .arg(input.canonicalize()?)
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .stdout(Stdio::piped())
            .spawn()?;
        let mut data = String::new();
        let read = child
            .stdout
            .take()
            .unwrap()
            .take(8 * MIB)
            .read_to_string(&mut data);
        if read.is_err() || data.len() as u64 == 8 * MIB {
            let _ = child.kill();
        }
        ensure!(
            child.wait()?.success() && (read? as u64) < 8 * MIB,
            "ISO: listing failed or too large"
        );
        for block in data
            .replace('\r', "")
            .split("\n\n")
            .filter(|b| !b.trim().is_empty())
        {
            let prop = |s: &str| block.lines().find_map(|l| l.strip_prefix(s));
            let key = prop("Path = ").context("ISO path")?.replace('\\', "/");
            if key.starts_with("[BOOT]/") || prop("Folder = ") == Some("+") {
                continue;
            }
            let len = prop("Size = ").context("ISO size")?.parse()?;
            insert(&mut list, key.clone(), PathBuf::from(key), len)?;
        }
    }
    Ok(list)
}
fn analyze(files: &Files, limit: u64) -> Result<Setup> {
    let mut bytes = 0u64;
    let mut loaders = vec![];
    for (k, (_, len)) in files {
        if matches!(
            k.as_str(),
            "efi/boot/bootx64.efi" | "efi/boot/bootaa64.efi" | "efi/boot/bootia32.efi"
        ) && *len > 0
        {
            loaders.push(k.clone())
        }
        ensure!(
            *len <= MAX || k == "sources/install.wim",
            "SIZE: oversized ESD or unsplittable file"
        );

        bytes = bytes.checked_add(*len).context("SIZE")?;
    }
    ensure!(
        bytes <= 48 * 1024 * MIB
            && loaders.len() == 1
            && ["sources/boot.wim", "setup.exe"]
                .iter()
                .all(|k| files.get(*k).is_some_and(|x| x.1 > 0)),
        "SETUP: need Setup, boot.wim and one EFI loader"
    );
    let payloads = [
        "sources/install.wim",
        "sources/install.esd",
        "sources/install.swm",
    ]
    .into_iter()
    .filter(|k| files.contains_key(*k))
    .collect::<Vec<_>>();
    ensure!(
        payloads.len() == 1 && files[payloads[0]].1 > 0,
        "SETUP: need exactly one WIM, ESD or split WIM set"
    );
    let existing_parts = files.keys().filter(|k| k.ends_with(".swm")).count();
    if existing_parts > 0 {
        ensure!(
            payloads[0] == "sources/install.swm"
                && (2..=128).contains(&existing_parts)
                && (1..=existing_parts)
                    .all(|i| files.get(&part_name(i)).is_some_and(|p| p.1 >= 208)),
            "SPLIT: need one complete, consecutively numbered install.swm set"
        );
    }
    let split = payloads[0].ends_with(".wim") && files[payloads[0]].1 > limit;
    Ok(Setup {
        architecture: loaders.remove(0),
        payload: payloads[0].into(),
        files: files.len(),
        bytes,
        split,
        existing_parts,
        payload_check: if existing_parts > 0 {
            "Split headers and file hashes".into()
        } else {
            "File hashes".into()
        },
        target: "UEFI FAT32 test disk".into(),
    })
}
fn part_name(i: usize) -> String {
    if i == 1 {
        "sources/install.swm".into()
    } else {
        format!("sources/install{i}.swm")
    }
}

// The WIM header contains a shared 16-byte image GUID and 1-based part numbers.
// A matching filename alone is insufficient to identify a split archive.
fn verify_headers(files: &Files, count: usize) -> Result<bool> {
    let mut compression = None;
    let mut guid = None;
    for i in 1..=count {
        let mut h = [0; 208];
        let mut f = regular(&files[&part_name(i)].0)?;
        f.read_exact(&mut h)?;
        let id: [u8; 16] = h[24..40].try_into()?;
        let lzms = u32::from_le_bytes(h[16..20].try_into()?) & 0x80000 != 0;
        ensure!(
            *compression.get_or_insert(lzms) == lzms,
            "SPLIT: inconsistent compression"
        );
        for resource in [48, 72, 96, 124] {
            let len =
                u64::from_le_bytes(h[resource..resource + 8].try_into()?) & 0x00ff_ffff_ffff_ffff;
            let offset = u64::from_le_bytes(h[resource + 8..resource + 16].try_into()?);
            ensure!(
                (resource != 48 || len > 0)
                    && (len == 0 || offset >= 208)
                    && offset
                        .checked_add(len)
                        .is_some_and(|end| end <= files[&part_name(i)].1),
                "SPLIT: truncated or invalid WIM resource"
            );
        }
        ensure!(
            &h[..8] == b"MSWIM\0\0\0"
                && u32::from_le_bytes(h[8..12].try_into()?) >= 208
                && id != [0; 16]
                && *guid.get_or_insert(id) == id
                && u16::from_le_bytes(h[40..42].try_into()?) as usize == i
                && u16::from_le_bytes(h[42..44].try_into()?) as usize == count,
            "SPLIT: unexpected WIM header, archive identity or part number"
        );
    }
    Ok(compression.unwrap_or(false))
}
pub fn windows_plan(input: &Path) -> Result<Setup> {
    let files = index(input)?;
    let plan = analyze(&files, MAX)?;
    if input.is_dir() {
        verify_headers(&files, plan.existing_parts)?;
    }
    Ok(plan)
}

struct Volume<'a>(&'a mut File);
impl Read for Volume<'_> {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        self.0.read(b)
    }
}
impl Write for Volume<'_> {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        self.0.write(b)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}
impl Seek for Volume<'_> {
    fn seek(&mut self, from: SeekFrom) -> io::Result<u64> {
        let err = || io::Error::from(io::ErrorKind::InvalidInput);
        let offset = match from {
            SeekFrom::Start(n) => n.checked_add(OFFSET),
            SeekFrom::Current(n) => self.0.stream_position()?.checked_add_signed(n),
            SeekFrom::End(n) => self.0.metadata()?.len().checked_add_signed(n),
        }
        .filter(|n| *n >= OFFSET)
        .ok_or_else(err)?;
        Ok(self.0.seek(SeekFrom::Start(offset))? - OFFSET)
    }
}
fn extract(iso: &Path, files: &mut Files, dir: &Path, job: &Job) -> Result<()> {
    let begin = Instant::now();
    let mut copied = 0;
    let total = files.values().map(|(_, n)| *n).sum();
    for (i, (_, (key, size))) in files.iter_mut().enumerate() {
        job.progress("Extracting", copied, total, begin)?;
        let dst = dir.join(format!("setup-{i}"));
        let mut file = create(&dst)?;
        let mut child = seven()?
            .args(["x", "-so", "-spd", "--"])
            .arg(iso.canonicalize()?)
            .arg(&*key)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let n = io::copy(&mut child.stdout.take().unwrap().take(*size + 1), &mut file);
        if n.as_ref().ok() != Some(size) {
            let _ = child.kill();
        }
        ensure!(
            child.wait()?.success() && n? == *size,
            "ISO: member extraction failed"
        );
        copied += *size;
        *key = dst;
    }
    Ok(())
}
pub struct IsoReview {
    path: PathBuf,
    digest: String,
    issued: Instant,
}
impl IsoReview {
    pub fn preview(input: &Path) -> Result<(Self, serde_json::Value)> {
        let plan = windows_plan(input)?;
        let (container, digest) = if input.is_dir() {
            let entries = index(input)?
                .into_iter()
                .map(|(name, (p, len))| Ok((name, len, identity(&regular(&p)?.metadata()?)?)))
                .collect::<Result<Vec<_>>>()?;
            (plan.bytes, hash(&serde_json::to_vec(&(&plan, entries))?))
        } else {
            let mut file = regular(input)?;
            (
                file.metadata()?.len(),
                hash(&serde_json::to_vec(&(
                    &plan,
                    digest_file(&mut file)?,
                    identity(&file.metadata()?)?,
                ))?),
            )
        };
        let data = serde_json::json!({"name":input.file_name().unwrap_or_default().to_string_lossy(),
            "digest":digest,"installer":true,"plan":{"capacity":0,"blocked":null,
            "source":{"container":container,"logical":plan.bytes,"format":"Windows Setup",
                "evidence":format!("{} · {} files",plan.architecture,plan.files),
                "warning":if plan.split{"Split install.wim and verify all parts."}else{"Verify the boot path and each file."}}}});
        Ok((
            Self {
                path: input.into(),
                digest,
                issued: Instant::now(),
            },
            data,
        ))
    }
    fn check(&self, approval: &str) -> Result<()> {
        ensure!(
            self.digest == approval && self.issued.elapsed() < Duration::from_secs(300),
            "STALE: review Setup media again"
        );
        let (next, _) = Self::preview(&self.path)?;
        ensure!(
            self.digest == next.digest,
            "CHANGED: review Setup media again"
        );
        Ok(())
    }
    #[cfg(target_os = "macos")]
    pub fn usb(
        self,
        approval: &str,
        id: &str,
        root: &Path,
        job: &Job,
    ) -> Result<serde_json::Value> {
        self.check(approval)?;
        crate::usb::install(&self.path, id, root, job)
    }
    pub fn execute(self, approval: &str, root: &Path, job: &Job) -> Result<serde_json::Value> {
        self.check(approval)?;
        windows_build(&self.path, root, None, job)
    }
}
pub fn windows_build(
    input: &Path,
    root: &Path,
    split_mib: Option<u32>,
    job: &Job,
) -> Result<serde_json::Value> {
    let dir = private_run(root)?;
    let lock = create(&dir.join("active"))?;
    fs2::FileExt::try_lock_exclusive(&lock)?;
    let mut result = serde_json::json!({"schema":1,"build":VERSION,"operation_id":dir.file_name().unwrap().to_string_lossy(),
        "operation":"Construct Windows Setup","boot_witnessed":false,"write_complete":false,"read_back_verified":false,
        "outcome":"Interrupted","may_be_incomplete":true});
    save(&dir, "pending.json", &result)?;
    let start = Instant::now();
    match construct(input, &dir, split_mib, job) {
        Ok(value) => result = value,
        Err(e) => {
            let msg = e.to_string();
            let partial = dir.join("setup.img").exists();
            result["outcome"] = if msg.starts_with("CANCELLED") {
                "Cancelled"
            } else if partial {
                "Failed"
            } else {
                "Refused"
            }
            .into();
            result["error"] = msg.into();
            result["may_be_incomplete"] = partial.into();
        }
    }
    result["elapsed_ms"] = serde_json::json!(start.elapsed().as_millis());
    save(&dir, "receipt.json", &result)?;
    Ok(result)
}
fn construct(
    input: &Path,
    dir: &Path,
    split_mib: Option<u32>,
    job: &Job,
) -> Result<serde_json::Value> {
    let (files, plan) = prepare(input, dir, split_mib, job)?;
    write_image(files, plan, dir, job)
}

pub(crate) fn prepare(
    input: &Path,
    dir: &Path,
    split_mib: Option<u32>,
    job: &Job,
) -> Result<(Files, Setup)> {
    let mut files = index(input)?;
    let limit = split_mib.map(|v| v as u64 * MIB).unwrap_or(MAX);
    ensure!((MIB..=MAX).contains(&limit), "SPLIT_SIZE: 1–4095 MiB");
    let mut plan = analyze(&files, limit)?;
    job.check()?;
    if !input.is_dir() {
        let id = identity(&regular(input)?.metadata()?)?;
        extract(input, &mut files, dir, job)?;
        ensure!(
            id == identity(&regular(input)?.metadata()?)?,
            "CHANGED: installer changed during extraction"
        );
    }
    // Preserve Microsoft solid-compressed SWM sets without decoding or
    // recompressing them. Older wimlib cannot assemble their lookup tables.
    // A byte-copy verdict is distinct from a successful Windows image apply.
    let solid = verify_headers(&files, plan.existing_parts)?;
    if solid {
        plan.payload_check = "Solid SWM • archive headers, bounds and file hashes only".into();
    }
    if plan.existing_parts > 0 && !solid {
        let mut verify = tool("wimlib-imagex");
        verify
            .arg("verify")
            .arg(files[&part_name(1)].0.canonicalize()?);
        for i in 2..=plan.existing_parts {
            let mut arg = std::ffi::OsString::from("--ref=");
            arg.push(files[&part_name(i)].0.canonicalize()?);
            verify.arg(arg);
        }
        match verify
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
        {
            Ok(status) => {
                ensure!(
                    status.success(),
                    "SPLIT: existing WIM failed resource verification"
                );
                plan.payload_check = "WIM resources and file hashes".into();
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
    }
    if plan.split {
        let (payload, _) = files.remove("sources/install.wim").unwrap();
        let parts = dir.join("parts");
        fs::create_dir(&parts)?;
        let mut cmd = tool("wimlib-imagex");
        let status = cmd
            .arg("split")
            .arg(payload.canonicalize()?)
            .arg(parts.join("install.swm"))
            .arg(split_mib.unwrap_or(3800).to_string())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .context("DEPENDENCY: install wimlib-imagex")?;
        ensure!(status.success(), "SPLIT: check WIM integrity");
        let n = fs::read_dir(&parts)?.count();
        ensure!((2..5000).contains(&n), "SPLIT: part count");
        for i in 1..=n {
            let part = if i == 1 {
                "install.swm".into()
            } else {
                format!("install{i}.swm")
            };
            let p = parts.join(&part);
            let size = regular(&p)?.metadata()?.len();
            ensure!((1..=MAX).contains(&size), "SPLIT: part exceeds FAT32 limit");
            insert(&mut files, format!("sources/{part}"), p, size)?;
        }
        let status = tool("wimlib-imagex")
            .current_dir(&parts)
            .args(["verify", "install.swm", "--ref=install*.swm"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()?;
        ensure!(status.success(), "SPLIT: verification failed");
        plan.payload_check = "Transformed WIM resources and file hashes".into();
    }
    Ok((files, plan))
}
fn write_image(files: Files, plan: Setup, dir: &Path, job: &Job) -> Result<serde_json::Value> {
    let size = files.values().map(|(_, s)| *s).sum::<u64>();
    let capacity = (size + size / 16 + files.len() as u64 * 32768 + 64 * MIB).next_multiple_of(MIB);
    let mut mbr = [0u8; 512];
    mbr[450] = 0x0c;
    mbr[454..458].copy_from_slice(&2048u32.to_le_bytes());
    mbr[458..462].copy_from_slice(&(((capacity - OFFSET) / 512) as u32).to_le_bytes());
    mbr[510..].copy_from_slice(&[85, 170]);
    job.check()?;
    let mut output = create(&dir.join("setup.img"))?;
    output.set_len(capacity)?;
    output.write_all(&mbr)?;
    output.seek(SeekFrom::Start(OFFSET))?;
    fatfs::format_volume(
        Volume(&mut output),
        FormatVolumeOptions::new()
            .fat_type(FatType::Fat32)
            .bytes_per_cluster(if capacity < 512 * MIB { 512 } else { 4096 })
            .volume_label(*b"BITPOUR    "),
    )?;
    for boot in [OFFSET, OFFSET + 6 * 512] {
        output.seek(SeekFrom::Start(boot + 28))?;
        output.write_all(&2048u32.to_le_bytes())?;
    }
    output.seek(SeekFrom::Start(OFFSET))?;
    let fs = FileSystem::new(Volume(&mut output), FsOptions::new())?;
    let mut manifest = BTreeMap::new();
    let begin = Instant::now();
    let mut pos = 0;
    for (key, (path, n)) in files {
        job.progress("Copying", pos, size, begin)?;
        pos += n;
        let mut file = regular(&path)?;
        let digest = digest_file(&mut file)?;
        file.rewind()?;
        let root = fs.root_dir();
        let mut sub = root.clone();
        let mut it = key.split('/').peekable();
        while let Some(segment) = it.next() {
            if it.peek().is_some() {
                sub = sub.create_dir(segment)?
            } else {
                ensure!(sub.open_file(segment).is_err(), "FAT: path collision");
                let mut f = sub.create_file(segment)?;
                ensure!(
                    io::copy(&mut (&mut file).take(n + 1), &mut f)? == n,
                    "CHANGED: source size changed"
                );
                f.flush()?;
            }
        }
        manifest.insert(key, digest);
    }
    fs.unmount()?;
    output.sync_all()?;
    output.rewind()?;
    let mut actual = [0; 512];
    output.read_exact(&mut actual)?;
    ensure!(
        actual == mbr && output.metadata()?.len() == capacity,
        "MBR: failed read-back"
    );
    output.seek(SeekFrom::Start(OFFSET))?;
    let fs = FileSystem::new(Volume(&mut output), FsOptions::new())?;
    ensure!(fs.fat_type() == FatType::Fat32, "FAT32 required");
    let begin = Instant::now();
    let mut checked = 0;
    for (key, digest) in &manifest {
        job.progress("Verifying", checked, size, begin)?;
        let mut file = fs.root_dir().open_file(key)?;
        let mut h = Sha256::new();
        checked += io::copy(&mut file, &mut h)?;
        ensure!(
            format!("{:x}", h.finalize()) == *digest,
            "MISMATCH: Setup file failed verification"
        );
    }
    fs.unmount()?;
    let image_sha256 = digest_file(&mut output)?;
    let result = serde_json::json!({"image_sha256":image_sha256,"schema":1,"build":VERSION,"operation_id":dir.file_name().unwrap().to_string_lossy(),
      "operation":"Construct Windows Setup","plan":plan,"capacity":capacity,"manifest":manifest,"written":size,"checked":checked,"may_be_incomplete":false,
      "write_complete":true,"read_back_verified":true,"boot_witnessed":false,"outcome":"Verified"});
    ensure!(checked == size, "SIZE: read-back count differs");
    job.check()?;
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn boundaries() {
        let mut files = Files::new();
        for name in [
            "efi/boot/bootx64.efi",
            "setup.exe",
            "sources/boot.wim",
            "sources/install.wim",
        ] {
            insert(&mut files, name.into(), PathBuf::new(), 1).unwrap();
        }
        for (size, split) in [(MAX, false), (MAX + 1, true)] {
            files.get_mut("sources/install.wim").unwrap().1 = size;
            assert_eq!(analyze(&files, MAX).unwrap().split, split);
        }
        files.remove("sources/install.wim");
        insert(
            &mut files,
            "sources/install.esd".into(),
            PathBuf::new(),
            MAX + 1,
        )
        .unwrap();
        assert!(analyze(&files, MAX).is_err());
        for key in [
            "../file", "C:bad", "/outside", "x//y", "con.txt", "a\\b", "a/.",
        ] {
            assert!(valid(key).is_err())
        }
    }
}
