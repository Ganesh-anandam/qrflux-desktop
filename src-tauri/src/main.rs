#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use rusqlite::Connection;
use serde::Deserialize;
use tauri::Manager;

#[derive(Deserialize)]
struct Session {
    v: u8,
    proto: String,
    port: u16,
    exp: u64,
    files: Vec<FileEntry>,
    total: u64,
}

#[derive(Deserialize)]
struct FileEntry {
    size: u64,
}

// Check metadata only. Never persist a QR payload or its credentials.
fn inspect(raw: &str, now: u64) -> Option<usize> {
    let s: Session = serde_json::from_str(raw).ok()?;
    let bytes = s.files.iter().try_fold(0u64, |n, f| n.checked_add(f.size))?;
    (s.v == 1 && s.proto == "ftp" && s.port != 0 && s.exp > now
        && !s.files.is_empty() && bytes == s.total).then_some(s.files.len())
}

fn initialize(db: &Connection) -> rusqlite::Result<()> {
    db.execute_batch("CREATE TABLE IF NOT EXISTS transfers (
        id INTEGER PRIMARY KEY, completed_at INTEGER NOT NULL,
        file_count INTEGER NOT NULL, byte_count INTEGER NOT NULL
    )")
}

#[tauri::command]
async fn check_engine(app: tauri::AppHandle) -> Result<String, String> {
    let dir = app.path().app_local_data_dir().map_err(|_| "No data directory")?;
    tokio::task::spawn_blocking(move || {
        std::fs::create_dir_all(&dir).map_err(|_| "Storage unavailable")?;
        let db = Connection::open(dir.join("history.sqlite")).map_err(|_| "Database unavailable")?;
        initialize(&db).map_err(|_| "History unavailable")?;
        if inspect(include_str!("../fixtures/session.json"), 100) != Some(2) {
            return Err("Session check failed".to_string());
        }
        Ok("Rust, SQLite and QRFlux v1 metadata checks passed.".to_string())
    }).await.map_err(|_| "Engine unavailable".to_string())?
}

fn main() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![check_engine])
        .run(tauri::generate_context!())
        .expect("Failed to start QRFlux Desktop");
}

#[cfg(test)]
mod tests {
    use super::*;
    const SAMPLE: &str = include_str!("../fixtures/session.json");

    #[test]
    fn accepts_v1_and_rejects_expired_or_inconsistent_metadata() {
        assert_eq!(inspect(SAMPLE, 100), Some(2));
        assert_eq!(inspect(SAMPLE, 200), None);
        assert_eq!(inspect(&SAMPLE.replace("1200", "1100"), 100), None);
        assert_eq!(inspect("{}", 100), None);
    }

    #[test]
    fn history_initialization_is_repeatable() {
        let db = Connection::open_in_memory().unwrap();
        initialize(&db).unwrap();
        initialize(&db).unwrap();
        assert_eq!(db.query_row("SELECT COUNT(*) FROM transfers", [], |row| row.get::<_, i64>(0)).unwrap(), 0);
    }
}
