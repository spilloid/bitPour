//! All destination operations are relative to held directory descriptors. Never
//! turn a stale mount point back into an absolute write path after disconnect.
use super::*;
use std::{
    ffi::CString,
    os::unix::{
        fs::MetadataExt,
        io::{AsRawFd, FromRawFd},
    },
};

pub struct Directory(File);
fn name(s: &str) -> Result<CString> {
    ensure!(
        !s.is_empty() && !s.contains('/') && !matches!(s, "." | ".."),
        "Invalid component"
    );
    Ok(CString::new(s)?)
}

impl Directory {
    pub fn pin(path: &Path, dev: u64) -> Result<Self> {
        use std::os::unix::fs::OpenOptionsExt;
        let f = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
            .open(path)?;
        ensure!(f.metadata()?.dev() == dev, "REPLACED: mount changed");
        Ok(Self(f))
    }
    pub fn child(&self, key: &str, new: bool) -> Result<Self> {
        let c = name(key)?;
        // SAFETY: a live directory descriptor and a checked single component.
        if new && unsafe { libc::mkdirat(self.0.as_raw_fd(), c.as_ptr(), 0o700) } != 0 {
            return Err(io::Error::last_os_error().into());
        }
        Ok(Self(self.open(key, libc::O_RDONLY | libc::O_DIRECTORY)?))
    }
    fn open(&self, key: &str, mode: i32) -> Result<File> {
        let c = name(key)?;
        // SAFETY: the descriptor stays borrowed and the C string lives through openat.
        let fd = unsafe {
            libc::openat(
                self.0.as_raw_fd(),
                c.as_ptr(),
                mode | libc::O_CLOEXEC | libc::O_NOFOLLOW | libc::O_NONBLOCK,
                0o600 as libc::c_int,
            )
        };
        if fd < 0 {
            return Err(io::Error::last_os_error().into());
        }
        // SAFETY: openat returned a fresh owned descriptor.
        let f = unsafe { File::from_raw_fd(fd) };
        ensure!(
            f.metadata()?.dev() == self.0.metadata()?.dev(),
            "REPLACED: crossed filesystem"
        );
        Ok(f)
    }
    pub fn member(
        &self,
        key: &str,
        create: bool,
        dirs: &mut std::collections::BTreeSet<String>,
    ) -> Result<File> {
        let mut dir = Self(self.0.try_clone()?);
        let mut prefix = String::new();
        let mut parts = key.split('/').peekable();
        while let Some(k) = parts.next() {
            if parts.peek().is_none() {
                let flags = if create {
                    libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL
                } else {
                    libc::O_RDONLY
                };
                let f = dir.open(k, flags)?;
                ensure!(f.metadata()?.is_file(), "Unexpected file type");
                #[cfg(target_os = "macos")]
                if !create {
                    // SAFETY: F_NOCACHE takes an integer flag on this open regular file.
                    ensure!(
                        unsafe { libc::fcntl(f.as_raw_fd(), libc::F_NOCACHE, 1) } == 0,
                        "Unable to set read-back cache policy"
                    );
                }
                return Ok(f);
            }
            prefix.push('/');
            prefix.push_str(k);
            dir = dir.child(k, create && dirs.insert(prefix.clone()))?;
        }
        bail!("Missing file component")
    }
    pub fn move_item(&self, key: &str, to: &Directory) -> Result<()> {
        let c = name(key)?;
        let a = self.0.as_raw_fd();
        let b = to.0.as_raw_fd();
        // SAFETY: both directories and names remain alive. Exclusive rename
        // refuses an existing destination, including a racing replacement.
        #[cfg(target_os = "macos")]
        let rc = unsafe { libc::renameatx_np(a, c.as_ptr(), b, c.as_ptr(), libc::RENAME_EXCL) };
        #[cfg(target_os = "linux")]
        let rc = unsafe { libc::renameat2(a, c.as_ptr(), b, c.as_ptr(), libc::RENAME_NOREPLACE) };
        if rc != 0 {
            return Err(io::Error::last_os_error().into());
        }
        Ok(())
    }
    pub fn remove_empty(&self, key: &str) -> Result<()> {
        let c = name(key)?;
        // SAFETY: remove only our empty staging directory relative to the pinned mount.
        let rc = unsafe { libc::unlinkat(self.0.as_raw_fd(), c.as_ptr(), libc::AT_REMOVEDIR) };
        if rc != 0 {
            return Err(io::Error::last_os_error().into());
        }
        Ok(())
    }
    pub fn flush(&self) -> Result<()> {
        Ok(self.0.sync_all()?)
    }
}
