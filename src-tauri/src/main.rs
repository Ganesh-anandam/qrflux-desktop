#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod transfer;

use std::{net::Ipv4Addr, path::PathBuf, sync::Mutex};
use tauri::Manager;
use tokio::net::TcpListener;
use transfer::{Progress, Report, Session};

#[derive(Default)]
struct Engine(Mutex<Option<(tauri::async_runtime::JoinHandle<()>, Progress)>>);

#[tauri::command]
fn addresses() -> Vec<Ipv4Addr> {
    transfer::addresses()
}

#[tauri::command]
fn progress(engine: tauri::State<Engine>) -> Report {
    engine
        .0
        .lock()
        .unwrap()
        .as_ref()
        .map(|(_, p)| p.lock().unwrap().clone())
        .unwrap_or_default()
}

#[tauri::command]
fn stop(engine: tauri::State<Engine>) {
    if let Some((job, _)) = engine.0.lock().unwrap().take() {
        job.abort();
    }
}

fn log_batch(path: PathBuf, count: usize, total: u64) -> rusqlite::Result<()> {
    let db = rusqlite::Connection::open(path)?;
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS transfers (
        id INTEGER PRIMARY KEY, completed_at INTEGER NOT NULL,
        file_count INTEGER NOT NULL, byte_count INTEGER NOT NULL
    )",
    )?;
    db.execute(
        "INSERT INTO transfers(completed_at,file_count,byte_count) VALUES(?1,?2,?3)",
        rusqlite::params![transfer::now(), count, total],
    )?;
    Ok(())
}

fn run(
    app: tauri::AppHandle,
    engine: tauri::State<'_, Engine>,
    s: Session,
    mode: Mode,
) -> Result<(), String> {
    let mut slot = engine.0.lock().unwrap();
    if slot.is_some() {
        return Err("Close the current session first.".into());
    }
    let report = Progress::default();
    let p = report.clone();
    p.lock().unwrap().message = match mode {
        Mode::Send(..) => "Waiting for your phone",
        Mode::Receive(..) => "Connecting to your phone",
    }
    .into();
    let job = tauri::async_runtime::spawn(async move {
        let result = match mode {
            Mode::Send(l, files) => transfer::serve(l, &s, files, p.clone())
                .await
                .map(|_| "Files sent".to_string()),
            Mode::Receive(dir) => transfer::receive(&s, &dir, p.clone())
                .await
                .map(|folder| format!("Saved to {}", folder.display())),
        };
        let failed = result.is_err();
        let mut message = result.unwrap_or_else(|e| format!("Transfer stopped: {e}"));
        if !failed {
            let saved = tokio::task::spawn_blocking(move || {
                let dir = app.path().app_local_data_dir().ok()?;
                std::fs::create_dir_all(&dir).ok()?;
                log_batch(dir.join("history.sqlite"), s.files.len(), s.total).ok()
            })
            .await;
            if !matches!(saved, Ok(Some(()))) {
                message.push_str(" (history unavailable)")
            }
        }
        let mut r = p.lock().unwrap();
        r.message = message;
        r.failed = failed;
        r.done = true;
    });
    *slot = Some((job, report));
    Ok(())
}
enum Mode {
    Send(TcpListener, Vec<tokio::fs::File>),
    Receive(PathBuf),
}

#[tauri::command]
async fn share(
    app: tauri::AppHandle,
    engine: tauri::State<'_, Engine>,
    host: Ipv4Addr,
) -> Result<Option<Session>, String> {
    if !addresses().contains(&host) {
        return Err("Select the computer’s Wi-Fi address.".into());
    }
    let Some(selected) = rfd::AsyncFileDialog::new().pick_files().await else {
        return Ok(None);
    };
    let paths: Vec<_> = selected.iter().map(|file| file.path().to_owned()).collect();
    let l = TcpListener::bind((host, 2121))
        .await
        .map_err(|_| "Cannot open port 2121. Close any other QRFlux sender.")?;
    let s = Session::create(host, 2121, &paths).map_err(|e| e.to_string())?;
    let mut files = vec![];
    for path in paths {
        files.push(
            tokio::fs::File::open(path)
                .await
                .map_err(|_| "Cannot open selected file")?,
        )
    }
    run(app, engine, s.clone(), Mode::Send(l, files))?;
    Ok(Some(s))
}
#[tauri::command]
fn inspect(raw: String) -> Result<Session, String> {
    Session::parse(&raw).map_err(|e| e.to_string())
}
#[tauri::command]
async fn download(
    app: tauri::AppHandle,
    engine: tauri::State<'_, Engine>,
    raw: String,
) -> Result<bool, String> {
    let s = inspect(raw)?;
    let Some(folder) = rfd::AsyncFileDialog::new().pick_folder().await else {
        return Ok(false);
    };
    run(app, engine, s, Mode::Receive(folder.path().to_owned()))?;
    Ok(true)
}
fn main() {
    tauri::Builder::default()
        .manage(Engine::default())
        .invoke_handler(tauri::generate_handler![
            share, addresses, download, inspect, progress, stop
        ])
        .run(tauri::generate_context!())
        .expect("Failed to start QRFlux Desktop");
}

#[test]
fn history_stores_aggregate_counts() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("history.sqlite");
    log_batch(path.clone(), 1, 42).unwrap();
    log_batch(path.clone(), 2, 7).unwrap();
    assert_eq!(
        rusqlite::Connection::open(path)
            .unwrap()
            .query_row("SELECT SUM(byte_count) FROM transfers", [], |row| row
                .get::<_, i64>(0))
            .unwrap(),
        49
    );
}
