#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
use bitpour_engine::*;
use serde_json::{json, Value};
use std::{
    io::Write,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Mutex,
    },
};
use tauri::{DragDropEvent, Emitter, Manager, State, WindowEvent};

enum Task {
    Restore(Box<Review>),
    Setup(installer::IsoReview),
}
#[derive(Default)]
struct Session {
    source: Option<(PathBuf, bool)>,
    review: Option<Task>,
    sample: Option<PathBuf>,
    busy: bool,
}
#[derive(Default)]
struct Work {
    inner: Mutex<Session>,
    cancel: AtomicBool,
}
fn runs(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    app.path()
        .app_local_data_dir()
        .map(|p| p.join("runs"))
        .map_err(|e| e.to_string())
}
#[tauri::command]
async fn status(app: tauri::AppHandle) -> Result<Value, String> {
    let root = runs(&app)?;
    tauri::async_runtime::spawn_blocking(move || {
        #[cfg(target_os = "macos")]
        let drives = {
            let work = app.state::<Work>();
            let source = work.inner.lock().unwrap().source.clone();
            usb::devices_for(source.as_ref().map(|s| s.0.as_path()))
        };
        #[cfg(not(target_os = "macos"))]
        let drives = native::devices();
        json!({"usb":cfg!(target_os="macos"),"drives":drives,"interrupted":interrupted(&root)})
    })
    .await
    .map_err(|e| e.to_string())
}
#[tauri::command]
async fn choose(app: tauri::AppHandle, folder: bool) -> Result<bool, String> {
    let file = if folder {
        rfd::AsyncFileDialog::new().pick_folder().await
    } else {
        rfd::AsyncFileDialog::new()
            .add_filter("Disk image", &["img", "raw", "vmdk", "iso"])
            .pick_file()
            .await
    };
    if let Some(f) = file {
        select(&app, f.path().to_owned())?;
        return Ok(true);
    }
    Ok(false)
}
fn select(app: &tauri::AppHandle, p: PathBuf) -> Result<(), String> {
    let work = app.state::<Work>();
    let mut s = work
        .inner
        .try_lock()
        .map_err(|_| "Inspection in progress")?;
    if s.busy {
        return Err("A write is active".into());
    }
    s.review = None;
    s.source = Some((p, false));
    Ok(())
}
#[tauri::command]
async fn preview(
    app: tauri::AppHandle,
    sample: bool,
    raw: bool,
    setup: bool,
    capacity: Option<u64>,
) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || -> anyhow::Result<Value> {
        let root = runs(&app).map_err(anyhow::Error::msg)?;
        let work = app.state::<Work>();
        let mut s = work.inner.lock().unwrap();
        anyhow::ensure!(!s.busy, "Job in progress");
        s.review = None;
        if sample {
            if s.sample.is_none() {
                let path = private_run(&root)?.join("Spillers lab.img");
                let mut f = create(&path)?;
                let mut mbr = [0; 512];
                mbr[..7].copy_from_slice(b"bitPour");
                mbr[450] = 0x83;
                mbr[454..458].copy_from_slice(&2048u32.to_le_bytes());
                mbr[458..462].copy_from_slice(&(192 * 1024u32 - 2048).to_le_bytes());
                mbr[510..].copy_from_slice(&[85, 170]);
                f.write_all(&mbr)?;
                f.set_len(96 * 1024 * 1024)?;
                f.sync_all()?;
                s.sample = Some(path)
            }
            s.source = Some((s.sample.clone().unwrap(), true));
        }
        let (path, builtin) = s
            .source
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("Choose an image first"))?;
        if setup || path.is_dir() {
            let (review, data) = installer::IsoReview::preview(path)?;
            s.review = Some(Task::Setup(review));
            return Ok(data);
        }
        let source = Source::open(path, *builtin || raw)?;
        let review = Review::new(source, capacity, 512);
        let reply = json!({"name":path.file_name().unwrap_or_default().to_string_lossy(),
            "plan":review.plan(),"digest":review.plan().digest(),"sample":builtin});
        s.review = Some(Task::Restore(Box::new(review)));
        Ok(reply)
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())
}
#[tauri::command]
fn cancel(work: State<'_, Work>) {
    work.cancel.store(true, Ordering::Release)
}
#[tauri::command]
async fn start(
    app: tauri::AppHandle,
    digest: String,
    target: Option<String>,
) -> Result<Value, String> {
    let root = runs(&app)?;
    let work = app.state::<Work>();
    let review = {
        let mut s = work.inner.lock().unwrap();
        let review = s.review.take().ok_or("Review the plan again")?;
        if s.busy || matches!(&review,Task::Restore(r) if r.plan().blocked.is_some()) {
            return Err("Plan blocked".into());
        }
        work.cancel.store(false, Ordering::Release);
        s.busy = true;
        review
    };
    let handle = app.clone();
    let r = tauri::async_runtime::spawn_blocking(move || {
        let w = handle.state::<Work>();
        let job = Job {
            cancel: &w.cancel,
            notify: &|p| {
                let _ = handle.emit("progress", p);
            },
        };
        if let Some(id) = target {
            #[cfg(target_os = "macos")]
            if let Task::Setup(r) = review {
                return r.usb(&digest, &id, &root, &job);
            }
            anyhow::bail!("USB is available only for Windows Setup on macOS. Review {id} again.");
        }
        match review {
            Task::Restore(r) => execute(*r, &digest, &root, None, &job).map(|v| json!(v)),
            Task::Setup(r) => r.execute(&digest, &root, &job),
        }
    })
    .await;
    work.inner.lock().unwrap().busy = false;
    r.map_err(|e| e.to_string())?.map_err(|e| e.to_string())
}
fn main() {
    tauri::Builder::default()
        .manage(Work::default())
        .on_window_event(|window, event| {
            if let WindowEvent::DragDrop(DragDropEvent::Drop { paths, .. }) = event {
                if paths.len() == 1 && select(window.app_handle(), paths[0].clone()).is_ok() {
                    let _ = window.emit("selected", ());
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            choose, status, preview, cancel, start
        ])
        .run(tauri::generate_context!())
        .expect("Unable to open bitPour")
}
