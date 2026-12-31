use super::*;
use std::io::{Seek, SeekFrom};

const SECTOR: u64 = 512;
const MAX_GRAINS: u64 = 4_194_304;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Image {
    pub format: String,
    pub evidence: String,
    pub container: u64,
    pub logical: u64,
    pub source_sha256: String,
    pub identity: String,
    pub hole: Option<u64>,
    pub warning: String,
}

pub struct Source {
    file: File,
    pub image: Image,
    map: Option<Vec<u32>>,
    name: PathBuf,
    explicit: bool,
}

fn u16_at(d: &[u8], i: usize) -> u16 {
    u16::from_le_bytes(d[i..i + 2].try_into().unwrap())
}
fn u32_at(d: &[u8], i: usize) -> u32 {
    u32::from_le_bytes(d[i..i + 4].try_into().unwrap())
}
fn u64_at(d: &[u8], i: usize) -> u64 {
    u64::from_le_bytes(d[i..i + 8].try_into().unwrap())
}
fn read(f: &mut File, pos: u64, size: usize) -> Result<Vec<u8>> {
    f.seek(SeekFrom::Start(pos))?;
    let mut b = vec![0; size];
    f.read_exact(&mut b)?;
    Ok(b)
}

// Accept only v1 uncompressed images with redundant tables and 64 KiB grains.
// Offsets are in sectors. Constrain them before multiplying or allocating.
fn sparse(f: &mut File, h: &[u8], len: u64, name: &Path) -> Result<(u64, Vec<u32>)> {
    ensure!(
        u32_at(h, 4) == 1
            && u32_at(h, 8) == 3
            && u64_at(h, 20) == 128
            && u32_at(h, 44) == 512
            && h[72..79] == [0, 10, 32, 13, 10, 0, 0]
            && h[79..512].iter().all(|v| *v == 0),
        "VMDK_FEATURE: expected a clean v1 monolithicSparse export without compression"
    );
    let capacity = u64_at(h, 12);
    ensure!(
        (1..=MAX_GRAINS * 128).contains(&capacity) && len % 512 == 0,
        "VMDK_SIZE: invalid or above 256 GiB"
    );
    let sectors = len / SECTOR;
    let n = capacity.div_ceil(128);
    let tables = n.div_ceil(512);
    let gd_len = (tables * 4).div_ceil(512);
    let (desc, ds, rgd, gd, overhead) = (
        u64_at(h, 28),
        u64_at(h, 36),
        u64_at(h, 48),
        u64_at(h, 56),
        u64_at(h, 64),
    );
    ensure!(
        desc == 1
            && (1..=128).contains(&ds)
            && rgd == 1 + ds
            && gd == rgd + gd_len + tables * 4
            && overhead == (gd + gd_len + tables * 4).next_multiple_of(128)
            && overhead <= sectors,
        "VMDK_LAYOUT: invalid descriptor, directory or grain area"
    );
    let d = read(f, 512, (ds * 512) as usize)?;
    let end = d.iter().position(|b| *b == 0).unwrap_or(d.len());
    ensure!(
        d[end..].iter().all(|b| *b == 0),
        "VMDK_DESCRIPTOR: trailing bytes"
    );
    let mut extent = false;
    let mut fields = std::collections::HashMap::new();
    for line in std::str::from_utf8(&d[..end])?.lines().map(str::trim) {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with("RW ") {
            let local = name
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or_default();
            ensure!(
                !local.is_empty()
                    && !local.contains(['/', '\\', ':', '"'])
                    && !extent
                    && line == format!("RW {capacity} SPARSE \"{local}\""),
                "VMDK_EXTENT: external, split or renamed extent"
            );
            extent = true;
        } else {
            let (k, v) = line
                .split_once('=')
                .context("VMDK_DESCRIPTOR: malformed field")?;
            let k = k.trim();
            ensure!(
                matches!(
                    k,
                    "version"
                        | "CID"
                        | "parentCID"
                        | "createType"
                        | "encoding"
                        | "ddb.virtualHWVersion"
                        | "ddb.adapterType"
                        | "ddb.geometry.cylinders"
                        | "ddb.geometry.heads"
                        | "ddb.geometry.sectors"
                        | "ddb.toolsVersion"
                        | "ddb.uuid.image"
                        | "ddb.longContentID"
                ) && fields.insert(k, v.trim()).is_none(),
                "VMDK_DESCRIPTOR: unsupported or duplicate field"
            );
        }
    }
    ensure!(
        extent
            && fields.get("version") == Some(&"1")
            && fields.get("parentCID") == Some(&"ffffffff")
            && fields.get("createType") == Some(&"\"monolithicSparse\"")
            && fields.get("CID").is_some_and(
                |s| (1..=8).contains(&s.len()) && s.bytes().all(|v| v.is_ascii_hexdigit())
            ),
        "VMDK_PARENT: requires a standalone sparse image"
    );
    // QEMU prints CID as hexadecimal without zero-padding. ParentCID must
    // still be the full reserved all-ones value for a standalone image.
    for (key, maximum) in [
        ("ddb.geometry.cylinders", u32::MAX),
        ("ddb.geometry.heads", 255),
        ("ddb.geometry.sectors", 63),
    ] {
        if let Some(value) = fields.get(key) {
            let size = value
                .trim_matches('"')
                .parse::<u32>()
                .context("VMDK_GEOMETRY: malformed CHS value")?;
            ensure!(
                size <= maximum && (size > 0 || key == "ddb.geometry.cylinders"),
                "VMDK_GEOMETRY: invalid CHS value"
            );
        }
    }
    let mut map = Vec::with_capacity(n as usize);
    let mut used = vec![false; n as usize];
    ensure!(
        sectors <= overhead + n * 128,
        "VMDK_SIZE: unexpected trailing data"
    );
    let dirs = read(f, gd * 512, tables as usize * 4)?;
    let back = read(f, rgd * 512, tables as usize * 4)?;
    for i in 0..tables {
        let a = u32_at(&dirs, i as usize * 4) as u64;
        let b = u32_at(&back, i as usize * 4) as u64;
        ensure!(
            a == gd + gd_len + i * 4 && b == rgd + gd_len + i * 4,
            "VMDK_TABLE: directory out of range"
        );
        let table = read(f, a * 512, 2048)?;
        ensure!(
            read(f, b * 512, 2048)? == table,
            "VMDK_TABLE: redundant table disagrees"
        );
        for j in 0..512 {
            let p = u32_at(&table, j * 4) as u64;
            if map.len() == n as usize {
                ensure!(p == 0, "VMDK_TABLE: excess entry");
                continue;
            }
            if p != 0 {
                ensure!(
                    p >= overhead && p % 128 == 0 && p + 128 <= sectors,
                    "VMDK_GRAIN: invalid offset"
                );
                ensure!(
                    !std::mem::replace(&mut used[((p - overhead) / 128) as usize], true),
                    "VMDK_GRAIN: aliased"
                );
            }
            map.push(p as u32);
        }
    }
    Ok((capacity * 512, map))
}

fn optical(f: &mut File, h: &[u8], len: u64) -> Result<bool> {
    let descriptors = h.get(32768..).unwrap_or_default();
    let udf = descriptors
        .as_chunks::<2048>()
        .0
        .iter()
        .take(64)
        .any(|d| matches!(&d[1..6], b"BEA01" | b"NSR02" | b"NSR03"));
    let iso = descriptors.get(1..6) == Some(b"CD001");
    let windows = h
        .windows(8)
        .any(|w| w.eq_ignore_ascii_case(b"boot.wim") || w.eq_ignore_ascii_case(b"bootmgr;"))
        || h.windows(9).any(|w| w.eq_ignore_ascii_case(b"setup.exe"));
    ensure!(
        !udf && !(iso && windows),
        "INSTALLER: UDF or Windows media needs installer inspection. Use windows-plan."
    );
    if !iso {
        ensure!(
            !descriptors
                .as_chunks::<2048>()
                .0
                .iter()
                .take(64)
                .any(|b| &b[1..6] == b"CD001"),
            "ISO_LAYOUT: unsupported descriptor sequence"
        );
        return Ok(false);
    }
    let p = descriptors
        .get(..2048)
        .context("ISO_LAYOUT: truncated primary volume descriptor")?;
    ensure!(
        p[0] == 1
            && p[6] == 1
            && u16_at(p, 128) == 2048
            && u32_at(p, 80) as u64 * 2048 <= len
            && h[510..512] == [85, 170],
        "OPTICAL_ONLY: no hybrid disk layout"
    );
    let parts = h[446..510].as_chunks::<16>().0.iter();
    let mut valid = false;
    for entry in parts {
        let start = u32_at(entry, 8) as u64;
        let count = u32_at(entry, 12) as u64;
        if count == 0 {
            continue;
        }
        ensure!(
            (start + count) * 512 <= len,
            "ISO_LAYOUT: partition outside disk"
        );
        if entry[0] == 128
            && matches!(entry[4], 0x17 | 0x00 | 0x83)
            && start <= 64
            && count * 512 >= len.saturating_sub(32768)
        {
            valid = true
        }
    }
    ensure!(
        valid && h[..440].iter().filter(|v| **v != 0).count() > 64,
        "OPTICAL_ONLY: no bootable hybrid MBR"
    );
    let boot = descriptors
        .as_chunks::<2048>()
        .0
        .iter()
        .take(64)
        .find(|b| b[..7] == *b"\0CD001\x01" && b[7..30] == *b"EL TORITO SPECIFICATION")
        .context("ISO_BOOT: missing El Torito record")?;
    let catalog = read(f, u32_at(boot, 71) as u64 * 2048, 64)?;
    ensure!(
        catalog[0] == 1
            && catalog[30..32] == [85, 170]
            && catalog[32..34] == [136, 0]
            && (0..32)
                .step_by(2)
                .fold(0u16, |s, i| s.wrapping_add(u16_at(&catalog, i)))
                == 0,
        "ISO_BOOT: invalid boot catalog"
    );
    let lba = u32_at(&catalog, 40) as u64;
    ensure!(
        lba >= 18
            && u16_at(&catalog, 38) > 0
            && lba * 2048 + u16_at(&catalog, 38) as u64 * 512 <= len
            && read(f, lba * 2048 + 64, 4)? == [0xfb, 0xc0, 0x78, 0x70],
        "ISO_BOOT: unsupported boot image, expected ISOLINUX hybrid"
    );
    Ok(true)
}

impl Source {
    pub fn open(name: &Path, explicit: bool) -> Result<Self> {
        let mut f = regular(name)?;
        let m = f.metadata()?;
        let len = m.len();
        ensure!(
            (512..=512 * 1024 * 1024 * 1024).contains(&len),
            "SIZE: expected a disk between 512 bytes and 512 GiB"
        );
        let h = read(&mut f, 0, len.min(1024 * 1024) as usize)?;
        let (format, evidence, logical, map, warning) = if h.starts_with(b"KDMV") {
            let (size, map) = sparse(&mut f, &h, len, name)?;
            (
                "VMware sparse",
                "v1 monolithicSparse · redundant grain tables agree",
                size,
                Some(map),
                "Use an offline export. Firmware, bootloader and storage drivers may differ.",
            )
        } else if optical(&mut f, &h, len)? {
            (
                "Hybrid ISO",
                "ISO9660 · hybrid MBR · El Torito · ISOLINUX",
                len,
                None,
                "Boot support depends on firmware.",
            )
        } else {
            let tail = read(&mut f, len - 512, 512)?;
            let ext = name
                .extension()
                .unwrap_or_default()
                .to_string_lossy()
                .to_lowercase();
            let bad: &[&[u8]] = &[
                b"QFI\xfb",
                b"vhdxfile",
                b"conectix",
                b"COWD",
                b"MSWIM",
                b"PK\x03\x04",
                b"\x1f\x8b",
                b"\xfd7zXZ",
                b"BZh",
                b"7z\xbc\xaf\x27\x1c",
                b"\x28\xb5\x2f\xfd",
                b"Rar!",
                b"<<< Oracle",
                b"<<< Sun",
                b"koly",
                b"NXSB",
            ];
            ensure!(
                !bad.iter().any(|s| h.starts_with(s))
                    && !tail.starts_with(b"conectix")
                    && !tail.starts_with(b"koly")
                    && h[64..68] != [0x7f, 0x10, 0xda, 0xbe]
                    && &h[32..36] != b"NXSB"
                    && !h.windows(10).any(|s| s == b"createType")
                    && !h.windows(15).any(|s| s == b"Disk Descriptor")
                    && !matches!(
                        ext.as_str(),
                        "iso" | "dmg" | "vmdk" | "qcow2" | "vhd" | "vhdx" | "vdi" | "wim" | "esd"
                    ),
                "UNSUPPORTED: container or installer cannot be restored as raw"
            );
            ensure!(
                explicit,
                "RAW_REQUIRED: select flat raw explicitly after checking your source"
            );
            (
                "Raw disk",
                "Explicit flat input · known length",
                len,
                None,
                "The disk layout will be copied without resizing.",
            )
        };
        ensure!(logical % 512 == 0, "ALIGNMENT: incomplete sector");
        let hole = map
            .as_ref()
            .and_then(|m| m.iter().position(|p| *p == 0))
            .map(|i| i as u64 * 65536);
        let identity = identity(&m)?;
        let source_sha256 = digest_file(&mut f)?;
        ensure!(
            identity == super::identity(&f.metadata()?)?,
            "CHANGED: source changed during inspection"
        );
        Ok(Self {
            file: f,
            image: Image {
                format: format.into(),
                evidence: evidence.into(),
                container: len,
                logical,
                source_sha256,
                identity,
                hole,
                warning: warning.into(),
            },
            map,
            name: name.into(),
            explicit,
        })
    }
    pub fn check(&self) -> Result<()> {
        ensure!(
            identity(&regular(&self.name)?.metadata()?)? == self.image.identity
                && identity(&self.file.metadata()?)? == self.image.identity,
            "CHANGED: reopen the source"
        );
        Ok(())
    }
    pub(crate) fn reopen(&self) -> Result<Self> {
        let next = Self::open(&self.name, self.explicit)?;
        ensure!(
            next.image == self.image,
            "CHANGED: source content or identity changed"
        );
        Ok(next)
    }
    pub fn chunk(&mut self, pos: u64, buf: &mut [u8]) -> Result<()> {
        ensure!(
            pos.checked_add(buf.len() as u64)
                .is_some_and(|x| x <= self.image.logical),
            "BOUNDS"
        );
        if let Some(map) = &self.map {
            let mut offset = pos;
            let mut dst = buf;
            while !dst.is_empty() {
                let grain = map[(offset / 65536) as usize];
                let within = offset % 65536;
                let (part, rest) = dst.split_at_mut(dst.len().min(65536 - within as usize));
                if grain == 0 {
                    part.fill(0)
                } else {
                    self.file
                        .seek(SeekFrom::Start(grain as u64 * 512 + within))?;
                    self.file.read_exact(part)?;
                }
                offset += part.len() as u64;
                dst = rest;
            }
        } else {
            self.file.seek(SeekFrom::Start(pos))?;
            self.file.read_exact(buf)?
        }
        Ok(())
    }
}
