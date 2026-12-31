#[cfg(all(target_os = "linux", target_env = "musl"))]
fn main() -> anyhow::Result<()> {
    use bitpour_engine::{native::linux::Approval, Job, Source};
    use std::{path::Path, sync::atomic::AtomicBool};
    anyhow::ensure!(
        std::fs::read_to_string("/proc/1/comm")?.trim() == "init"
            && std::fs::read_to_string("/sys/class/dmi/id/product_name")?.trim()
                == "bitPour disposable fixture",
        "Disposable guest only"
    );
    let src = Source::open(Path::new("/original.img"), true)?;
    let approved = Approval::stage("fixture-approved", src)?;
    println!("BP_STAGED");
    // The host harness swaps the attachment during this window for the negative test.
    std::thread::sleep(std::time::Duration::from_secs(5));
    let result = approved.commit(&Job {
        cancel: &AtomicBool::new(false),
        notify: &|_| {},
    });
    match result {
        Ok(r) => println!("BP_VERIFIED {}", r.target_sha256),
        Err(e) => println!("BP_REFUSED {e}"),
    }
    Ok(())
}
#[cfg(not(all(target_os = "linux", target_env = "musl")))]
fn main() {
    eprintln!("Build for a disposable x86_64-unknown-linux-musl initramfs only.")
}
