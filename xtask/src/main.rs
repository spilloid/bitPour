use anyhow::{ensure, Result};
use std::{env, path::Path, process::Command};
fn main() -> Result<()> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut args = env::args().skip(1);
    let name = args.next().unwrap_or_default();
    ensure!(
        matches!(
            name.as_str(),
            "demo" | "ui" | "test" | "bench" | "package" | "guest"
        ),
        "xtask demo [--file-only] | ui | test | bench | package | guest"
    );
    let result = Command::new(if cfg!(windows) { "python" } else { "python3" })
        .current_dir(root)
        .arg(format!("scripts/{name}.py"))
        .args(args)
        .status()?;
    std::process::exit(result.code().unwrap_or(1))
}
