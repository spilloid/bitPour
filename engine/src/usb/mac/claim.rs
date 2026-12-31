//! Session-scoped Disk Arbitration reservation. The caller still uses
//! descriptor-relative, no-overwrite file operations on the mounted volume.
use super::*;
use std::{
    ffi::{c_void, CString},
    ptr::null,
    sync::mpsc,
};
type Ref = *const c_void;
#[link(name = "DiskArbitration", kind = "framework")]
extern "C" {
    fn DASessionCreate(allocator: Ref) -> Ref;
    fn DASessionSetDispatchQueue(session: Ref, queue: Ref);
    fn DADiskCreateFromBSDName(allocator: Ref, session: Ref, name: *const libc::c_char) -> Ref;
    fn DADiskClaim(
        disk: Ref,
        opts: u32,
        release: extern "C" fn(Ref, Ref) -> Ref,
        rc: Ref,
        done: extern "C" fn(Ref, Ref, Ref),
        ctx: Ref,
    );
    fn DADiskIsClaimed(disk: Ref) -> u8;
    fn DADiskUnclaim(disk: Ref);
    fn DADissenterCreate(allocator: Ref, status: i32, message: Ref) -> Ref;
}
#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFRelease(obj: Ref);
}
extern "C" {
    fn dispatch_get_global_queue(priority: isize, flags: usize) -> Ref;
}
extern "C" fn busy(_: Ref, _: Ref) -> Ref {
    // SAFETY: DA takes ownership of the kDAReturnBusy dissenter.
    unsafe { DADissenterCreate(null(), 0xf8da0002u32 as i32, null()) }
}
extern "C" fn done(_: Ref, err: Ref, ctx: Ref) {
    // SAFETY: DA calls the completion once. Its owned sender can safely outlive
    // a timed-out receiver. No callback has a pointer to the caller's stack.
    let sender = unsafe { Box::from_raw(ctx as *mut mpsc::Sender<bool>) };
    let _ = sender.send(err.is_null());
}
pub(super) struct Claim {
    session: Ref,
    disk: Ref,
    owned: bool,
}
impl Claim {
    pub fn new(name: &str) -> Result<Self> {
        let name = CString::new(name)?;
        // SAFETY: all Create results are owned, checked, and released by Drop.
        unsafe {
            let session = DASessionCreate(null());
            ensure!(!session.is_null(), "Disk Arbitration unavailable");
            let mut claim = Self {
                session,
                disk: null(),
                owned: false,
            };
            DASessionSetDispatchQueue(session, dispatch_get_global_queue(0, 0));
            claim.disk = DADiskCreateFromBSDName(null(), session, name.as_ptr());
            ensure!(!claim.disk.is_null(), "USB unavailable");
            let (tx, rx) = mpsc::channel::<bool>();
            DADiskClaim(
                claim.disk,
                0,
                busy,
                null(),
                done,
                Box::into_raw(Box::new(tx)).cast(),
            );
            claim.owned = rx.recv_timeout(Duration::from_secs(10)).unwrap_or(false);
            ensure!(
                claim.held(),
                "BUSY: Disk Arbitration declined exclusive use"
            );
            Ok(claim)
        }
    }
    pub fn held(&self) -> bool {
        // SAFETY: the disk object is retained for this lifetime.
        self.owned && unsafe { DADiskIsClaimed(self.disk) != 0 }
    }
}
impl Drop for Claim {
    fn drop(&mut self) {
        // SAFETY: unschedule before releasing our retained DA objects.
        unsafe {
            if self.owned {
                DADiskUnclaim(self.disk)
            }
            DASessionSetDispatchQueue(self.session, null());
            if !self.disk.is_null() {
                CFRelease(self.disk)
            }
            CFRelease(self.session)
        }
    }
}
