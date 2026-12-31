use super::*;
use std::io::{Cursor, SeekFrom};
fn input(w: &Path, n: usize) -> PathBuf {
    let p = w.join("original.img");
    fs::write(&p, vec![0x55; n]).unwrap();
    p
}
fn review(p: &Path, capacity: Option<u64>) -> Review {
    Review::new(Source::open(p, true).unwrap(), capacity, 512)
}
fn run(root: &Path, r: Review) -> Receipt {
    let digest = r.plan().digest();
    execute(
        r,
        &digest,
        root,
        None,
        &Job {
            cancel: &AtomicBool::new(false),
            notify: &|_| {},
        },
    )
    .unwrap()
}
#[test]
fn bounds_and_guard() {
    let w = tempfile::tempdir().unwrap();
    let root = w.path();
    let p = input(root, 4096);
    let s = Source::open(&p, true).unwrap();
    for sector in [512, 4096] {
        assert!(Plan::new(&s.image, 4096, sector).blocked.is_none())
    }
    assert!(Plan::new(&s.image, 4096, 0).blocked.is_some());
    assert!(Plan::new(&s.image, 4095, 512).blocked.is_some());
    let r = review(&p, Some(3584));
    assert!(r.plan().blocked.as_ref().unwrap().starts_with("TOO_SMALL"));
    assert_eq!(fs::read_dir(root).unwrap().count(), 1);
    let refused = run(root, r);
    assert_eq!(refused.written, 0);
    assert!(!root.join(refused.operation_id).join("disk.img").exists());
    let good = run(root, review(&p, Some(4608)));
    let data = fs::read(root.join(&good.operation_id).join("disk.img")).unwrap();
    assert_eq!(data[..4096], [0x55; 4096]);
    assert_eq!(data[4096..], [0xa5; 512]);
    assert!(
        receipt(root, &good.operation_id)
            .unwrap()
            .read_back_verified
    )
}
#[test]
fn expired_modified_and_replaced() {
    let w = tempfile::tempdir().unwrap();
    let root = w.path();
    let p = input(root, 512);
    for case in 0..3 {
        let mut r = review(&p, None);
        match case {
            0 => r.issued -= Duration::from_secs(301),
            1 => fs::write(&p, [6; 512]).unwrap(),
            _ => {
                fs::rename(&p, root.join("other")).unwrap();
                fs::write(&p, [6; 512]).unwrap()
            }
        }
        let res = run(root, r);
        assert_eq!(res.outcome, "Refused");
        assert_eq!(res.written, 0);
        assert!(!root.join(res.operation_id).join("disk.img").exists());
    }
}
#[cfg(unix)]
#[test]
fn reject_links_and_existing() {
    let w = tempfile::tempdir().unwrap();
    let p = input(w.path(), 512);
    let link = w.path().join("link");
    std::os::unix::fs::symlink(&p, &link).unwrap();
    assert!(regular(&link).is_err());
    assert!(create(&link).is_err());
    assert!(create(&p).is_err());
    assert!(regular(Path::new("/dev/null")).is_err());
    let file = regular(&p).unwrap();
    fs::hard_link(&p, w.path().join("alias")).unwrap();
    assert!(same(&p, &file, 512).is_err());
    assert_eq!(fs::read(&p).unwrap(), [0x55; 512]);
}
#[test]
fn cancellation_and_contention() {
    let w = tempfile::tempdir().unwrap();
    let root = w.path();
    let p = input(root, 2 * BLOCK);
    let r = review(&p, None);
    let digest = r.plan().digest();
    let stop = AtomicBool::new(false);
    let res = execute(
        r,
        &digest,
        root,
        None,
        &Job {
            cancel: &stop,
            notify: &|e| {
                if e.phase == "Writing" && e.bytes > 0 {
                    let id = fs::read_dir(root)
                        .unwrap()
                        .flatten()
                        .find(|e| e.path().is_dir())
                        .unwrap()
                        .file_name();
                    assert!(receipt(root, id.to_str().unwrap()).is_err());
                    stop.store(true, Ordering::Release)
                }
            },
        },
    )
    .unwrap();
    assert_eq!(res.written, BLOCK as u64);
    assert!(res.may_be_incomplete);
    assert!(!res.read_back_verified);
    assert_eq!(res.outcome, "Cancelled");
    let file = regular(&root.join(res.operation_id).join("active")).unwrap();
    fs2::FileExt::try_lock_shared(&file).unwrap();
}
struct Broken {
    buf: Cursor<Vec<u8>>,
    fault: u8,
    synced: bool,
}
impl Seek for Broken {
    fn seek(&mut self, p: SeekFrom) -> io::Result<u64> {
        self.buf.seek(p)
    }
}
impl Read for Broken {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        if self.fault == 4 {
            return Err(io::Error::other("unplug"));
        }
        self.buf.read(b)
    }
}
impl Write for Broken {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        if self.fault == 1 && self.buf.position() > 20 {
            return Err(io::Error::other("full"));
        }
        self.buf.write(&b[..b.len().min(17)])
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
impl Disk for Broken {
    fn sync(&mut self) -> io::Result<()> {
        self.synced = true;
        if self.fault == 2 {
            return Err(io::Error::other("flush"));
        }
        if self.fault == 3 {
            self.buf.get_mut()[123] ^= 1
        }
        Ok(())
    }
}
#[test]
fn short_io_flush_damage_and_unplug() {
    let w = tempfile::tempdir().unwrap();
    let p = input(w.path(), 4096);
    for fault in 0..5 {
        let mut src = Source::open(&p, true).unwrap();
        let mut r = Receipt::new("test", Plan::new(&src.image, 4096, 512));
        let mut disk = Broken {
            buf: Cursor::new(vec![]),
            fault,
            synced: false,
        };
        let result = stream(
            &mut src,
            &mut disk,
            &mut r,
            &Job {
                cancel: &AtomicBool::new(false),
                notify: &|_| {},
            },
        );
        assert!(disk.synced);
        assert_eq!(result.is_ok(), fault == 0);
        assert_eq!(r.read_back_verified, fault == 0);
        if fault == 1 {
            assert_eq!(r.written, 34)
        }
        if fault == 2 {
            assert!(!r.write_complete)
        }
        if fault == 3 {
            assert_eq!(r.failed_range, Some([123, 124]))
        }
    }
}
#[test]
fn malformed_and_disguised() {
    let w = tempfile::tempdir().unwrap();
    let p = input(w.path(), 512);
    for prefix in [
        &b"KDMV"[..],
        b"QFI\xfb",
        b"vhdxfile",
        b"conectix",
        b"MSWIM",
        b"PK\x03\x04",
        b"# Disk DescriptorFile",
        b"koly",
    ] {
        let mut b = [0; 512];
        b[..prefix.len()].copy_from_slice(prefix);
        fs::write(&p, b).unwrap();
        assert!(Source::open(&p, true).is_err());
    }
    let mut optical = vec![0; 32774];
    optical[32769..].copy_from_slice(b"CD001");
    fs::write(&p, optical).unwrap();
    assert!(Source::open(&p, true).is_err());
    fs::write(&p, [1; 513]).unwrap();
    assert!(Source::open(&p, true).is_err())
}
