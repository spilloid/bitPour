use super::*;
#[cfg(any(target_os = "macos", all(unix, test)))]
use std::process::Command;

#[cfg(any(target_os = "macos", all(unix, test)))]
fn invocation(tool: &Path, volume: &Path) -> Command {
    let mut cmd = Command::new(tool);
    cmd.arg("--volume").arg(volume);
    cmd
}
pub fn plan(app: &Path) -> Result<serde_json::Value> {
    #[cfg(not(target_os = "macos"))]
    {
        let _ = app;
        bail!("MAC_REQUIRED: open a full Apple installer app on macOS. DMG files are unsupported.")
    }
    #[cfg(target_os = "macos")]
    {
        ensure!(
            app.extension().is_some_and(|x| x == "app") && app.symlink_metadata()?.is_dir(),
            "INSTALLER: select the full installer application"
        );
        let app = app.canonicalize()?;
        ensure!(
            app.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|s| s.starts_with("Install macOS ")),
            "INSTALLER: unsupported application"
        );
        let tool = app.join("Contents/Resources/createinstallmedia");
        let support = app.join("Contents/SharedSupport/SharedSupport.dmg");
        for p in [&tool, &support] {
            ensure!(
                p.canonicalize()? == *p && regular(p)?.metadata()?.len() > 0,
                "INSTALLER: incomplete or linked bundle"
            );
        }
        ensure!(
            regular(&support)?.metadata()?.len() > 1024 * 1024 * 1024,
            "INSTALLER: full payload missing"
        );
        for path in [&app, &tool] {
            let check = Command::new("/usr/bin/codesign")
                .args(["--verify", "--strict", "-R=anchor apple"])
                .arg(path)
                .output()?;
            ensure!(
                check.status.success(),
                "PROVENANCE: Apple signature could not be validated"
            );
        }
        let args = invocation(&tool, Path::new("/Volumes/<approved-volume>"))
            .get_args()
            .map(|v| v.to_string_lossy().into_owned())
            .collect::<Vec<_>>();
        Ok(
            serde_json::json!({"operation":"createinstallmedia","host":"macOS","target_os":"macOS",
            "args":args,"eligible":false,"blocked":"APFS volume mapping, host compatibility and native authorization are unqualified. No invocation."}),
        )
    }
}
#[cfg(unix)]
#[test]
fn apple_arguments() {
    #[cfg(unix)]
    {
        let w = tempfile::tempdir().unwrap();
        let standin = w.path().join("createinstallmedia");
        use std::os::unix::fs::PermissionsExt;
        fs::write(&standin, "#!/bin/sh\nprintf '%s\\n' \"$@\"\n").unwrap();
        fs::set_permissions(&standin, fs::Permissions::from_mode(0o700)).unwrap();
        let result = invocation(&standin, Path::new("/Volumes/Test USB"))
            .output()
            .unwrap();
        assert!(result.status.success());
        assert_eq!(result.stdout, b"--volume\n/Volumes/Test USB\n");
    }
}
