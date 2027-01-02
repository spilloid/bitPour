use anyhow::{ensure, Result};
use bitpour_engine::*;
use clap::{Args, Parser, Subcommand};
use serde_json::{json, Value};
use std::{
    io::{self, BufRead, Read},
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};

#[derive(Parser)]
#[command(
    version,
    about = "bitPour • image restore uses private files. macOS Windows USB needs local approval. Ctrl+C cancels."
)]
struct Cli {
    #[arg(long, global = true, default_value = "runs")]
    runs: PathBuf,
    #[command(subcommand)]
    command: Command,
}
#[derive(Args)]
struct Input {
    source: PathBuf,
    /// Deliberately interpret unrecognized sector-aligned input as flat
    #[arg(long)]
    raw: bool,
}
impl Input {
    fn open(&self) -> Result<Source> {
        Source::open(&self.source, self.raw)
    }
}
#[derive(Args)]
struct Proposal {
    #[command(flatten)]
    input: Input,
    /// New file capacity in bytes, defaults to logical size
    #[arg(long)]
    capacity: Option<u64>,
    #[arg(long, default_value_t = 512)]
    sector: u32,
}
impl Proposal {
    fn review(&self) -> Result<Review> {
        Ok(Review::new(self.input.open()?, self.capacity, self.sector))
    }
}
#[derive(Subcommand)]
enum Command {
    Devices,
    Inspect(Input),
    Plan(Proposal),
    /// Creates a new file. No destination path or overwrite mode.
    Write {
        #[command(flatten)]
        proposal: Proposal,
        #[arg(long, required = true)]
        test_disk: bool,
    },
    /// Compare a regular file without modifying it
    Verify {
        #[command(flatten)]
        input: Input,
        output: PathBuf,
    },
    Receipt {
        id: String,
    },
    Doctor,
    MacPlan {
        source: PathBuf,
    },
    /// Create Windows x64 media on a dedicated FAT32 USB. Requires local confirmation.
    #[cfg(target_os = "macos")]
    WindowsUsb {
        source: PathBuf,
        /// Attachment ID from bitpour devices. Device paths are never accepted.
        #[arg(long)]
        target: String,
    },
    /// Reverify and activate an intact, previously staged copy. New local approval required.
    #[cfg(target_os = "macos")]
    WindowsActivate {
        source: PathBuf,
        #[arg(long)]
        target: String,
        #[arg(long)]
        previous: String,
        /// Review a reconnected GPT volume as a new job with a new target ID.
        #[arg(long)]
        reconnected: bool,
        /// Older receipts only. Requires the original registry ID and GPT UUID from prior diagnostics.
        #[arg(
            long,
            requires = "reconnected",
            value_name = "REGISTRY_ID:PARTITION_UUID"
        )]
        legacy_attachment: Option<String>,
    },
    /// Recheck the files on a mounted installer against a verified local receipt
    WindowsCheck {
        id: String,
        volume: PathBuf,
    },
    WindowsPlan {
        source: PathBuf,
    },
    WindowsBuild {
        source: PathBuf,
        #[arg(long)]
        split_mib: Option<u32>,
        #[arg(long, required = true)]
        test_disk: bool,
    },
    /// Opt in to one read-only source for this stdio session
    Mcp(Input),
}
fn main() {
    match run() {
        Ok(code) => std::process::exit(code),
        Err(e) => {
            println!("{}", json!({"error":e.to_string()}));
            std::process::exit(2)
        }
    }
}
fn run() -> Result<i32> {
    let cli = Cli::parse();
    let root = cli.runs;
    let cancel = Arc::new(AtomicBool::new(false));
    let stop = cancel.clone();
    ctrlc::set_handler(move || stop.store(true, Ordering::Release))?;
    let job = Job {
        cancel: &cancel,
        notify: &|p| eprintln!("{}", serde_json::to_string(&p).unwrap()),
    };
    let mut code = 0;
    let output = match cli.command {
        Command::MacPlan { source } => apple::plan(&source)?,
        #[cfg(target_os = "macos")]
        Command::WindowsActivate {
            source,
            target,
            previous,
            reconnected,
            legacy_attachment,
        } => {
            let review = usb::Activation {
                previous: &previous,
                reconnected,
                legacy_attachment: legacy_attachment.as_deref(),
            };
            let r = usb::activate(&source, &target, &root, &job, review)?;
            code = match r["outcome"].as_str() {
                Some("Verified") => 0,
                Some("Cancelled") => 130,
                Some("Refused") => 2,
                _ => 3,
            };
            r
        }
        #[cfg(target_os = "macos")]
        Command::WindowsUsb { source, target } => {
            let r = usb::install(&source, &target, &root, &job)?;
            code = match r["outcome"].as_str() {
                Some("Verified") => 0,
                Some("Cancelled") => 130,
                Some("Refused") => 2,
                _ => 3,
            };
            r
        }
        Command::WindowsCheck { id, volume } => {
            match installer::check_installed(&root, &id, &volume, &job) {
                Ok(v) => v,
                Err(e) => {
                    code = 3;
                    json!({"outcome":"Failed","error":e.to_string(),"boot_witnessed":false})
                }
            }
        }
        Command::WindowsPlan { source } => json!(installer::windows_plan(&source)?),
        Command::WindowsBuild {
            source,
            split_mib,
            test_disk,
        } => {
            ensure!(test_disk, "Test disk required");
            let r = installer::windows_build(&source, &root, split_mib, &job)?;
            code = match r["outcome"].as_str() {
                Some("Verified") => 0,
                Some("Cancelled") => 130,
                Some("Refused") => 2,
                _ => 3,
            };
            r
        }
        Command::Devices => json!(native::devices()),
        Command::Inspect(i) => json!(i.open()?.image),
        Command::Plan(p) => {
            let review = p.review()?;
            if review.plan().blocked.is_some() {
                code = 2
            }
            json!(review.plan())
        }
        Command::Doctor => {
            json!({"version":VERSION,"host":std::env::consts::OS,"commands":COMMANDS,
            "interrupted":interrupted(&root),"physical_writes":cfg!(target_os="macos"),"raw_device_writes":false,"cancel":"Ctrl+C during foreground job"})
        }
        Command::Receipt { id } => report(&root, &id)?,
        Command::Mcp(i) => {
            mcp(i, &root)?;
            return Ok(0);
        }
        cmd => {
            let (review, path) = match cmd {
                Command::Write {
                    proposal,
                    test_disk,
                } => {
                    ensure!(test_disk, "Choose --test-disk");
                    (proposal.review()?, None)
                }
                Command::Verify { input, output } => {
                    let capacity = regular(&output)?.metadata()?.len();
                    (
                        Review::new(input.open()?, Some(capacity), 512),
                        Some(output),
                    )
                }
                _ => unreachable!(),
            };
            let approval = review.plan().digest();
            let r = execute(review, &approval, &root, path.as_deref(), &job)?;
            code = match r.outcome.as_str() {
                "Verified" => 0,
                "Refused" => 2,
                "Cancelled" => 130,
                _ => 3,
            };
            json!(r)
        }
    };
    println!("{output}");
    Ok(code)
}
fn mcp(input: Input, root: &std::path::Path) -> Result<()> {
    let mut stream = io::stdin().lock();
    loop {
        let mut line = String::new();
        if stream.by_ref().take(65537).read_line(&mut line)? == 0 {
            break;
        }
        ensure!(line.len() <= 65536, "MCP frame too long");
        let req: Value = serde_json::from_str(&line)?;
        let Some(id) = req.get("id") else { continue };
        let response = (|| -> Result<Value> {
            let result = match req["method"].as_str().unwrap_or_default() {
                "initialize" => {
                    json!({"protocolVersion":"2025-03-26","capabilities":{"tools":{}},"serverInfo":{"name":"bitpour","version":VERSION}})
                }
                "ping" => json!({}),
                "tools/list" => {
                    json!({"tools":(["inspect","plan","monitor","receipt","stage"].map(|name|{
                        let props=match name{
                            "receipt"=>json!({"id":{"type":"string"}}),
                            "plan"|"stage"=>json!({"capacity":{"type":"integer","minimum":0}}),
                            _=>json!({})};
                        json!({"name":name,"description":format!("{name} • read-only, operator-scoped source"),
                          "inputSchema":{"type":"object","properties":props,"additionalProperties":false}})
                    }))})
                }
                "tools/call" => {
                    let p = &req["params"];
                    let method = p["name"].as_str().unwrap_or_default();
                    let empty = json!({});
                    let args = p
                        .get("arguments")
                        .unwrap_or(&empty)
                        .as_object()
                        .ok_or_else(|| anyhow::anyhow!("Expected object"))?;
                    ensure!(
                        args.keys().all(|k| matches!(
                            (method, k.as_str()),
                            ("plan" | "stage", "capacity") | ("receipt", "id")
                        )),
                        "Unexpected argument. Approval is unavailable over MCP."
                    );
                    let data = match method {
                        "inspect" => json!(input.open()?.image),
                        "plan" | "stage" => {
                            let s = input.open()?;
                            let capacity = if let Some(c) = args.get("capacity") {
                                c.as_u64()
                                    .ok_or_else(|| anyhow::anyhow!("Invalid capacity"))?
                            } else {
                                s.image.logical
                            };
                            let plan = Plan::new(&s.image, capacity, 512);
                            if method == "stage" {
                                json!({"plan":plan,"status":"DENIED: no trusted physical approval surface","written":0})
                            } else {
                                json!(plan)
                            }
                        }
                        "monitor" => json!({"jobs":monitor(root)}),
                        "receipt" => json!(report(
                            root,
                            args.get("id").and_then(Value::as_str).unwrap_or("")
                        )?),
                        _ => anyhow::bail!("No such tool. Physical approval denied."),
                    };
                    json!({"content":[{"type":"text","text":data.to_string()}]})
                }
                _ => anyhow::bail!("Unknown method"),
            };
            Ok(result)
        })();
        println!(
            "{}",
            match response {
                Ok(r) => json!({"jsonrpc":"2.0","id":id,"result":r}),
                Err(e) =>
                    json!({"jsonrpc":"2.0","id":id,"error":{"code":-32602,"message":e.to_string()}}),
            }
        );
    }
    Ok(())
}
