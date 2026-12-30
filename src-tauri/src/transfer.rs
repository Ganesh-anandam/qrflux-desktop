use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    io::{self, Error},
    net::Ipv4Addr,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::{TcpListener, TcpStream},
    time::timeout,
};
use uuid::Uuid;

pub type Progress = Arc<Mutex<Report>>;
#[derive(Default, Clone, Serialize)]
pub struct Report {
    pub bytes: u64,
    pub message: String,
    pub done: bool,
    pub failed: bool,
}

#[derive(Serialize, Deserialize, Clone)]
pub struct Entry {
    pub name: String,
    pub size: u64,
}
#[derive(Serialize, Deserialize, Clone)]
pub struct Session {
    v: u8,
    proto: String,
    pub host: Ipv4Addr,
    pub port: u16,
    #[serde(default)]
    sid: String,
    user: String,
    pass: String,
    pub code: String,
    pub exp: u64,
    pub files: Vec<Entry>,
    pub total: u64,
}
pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
pub fn addresses() -> Vec<Ipv4Addr> {
    let mut ips: Vec<_> = if_addrs::get_if_addrs()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|iface| match iface.ip() {
            std::net::IpAddr::V4(ip) if ip.is_private() => Some(ip),
            _ => None,
        })
        .collect();
    ips.sort();
    ips.dedup();
    ips
}
fn safe(name: &str) -> bool {
    let stem = name
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end()
        .to_uppercase();
    !name.is_empty()
        && name.len() <= 240
        && name == name.trim()
        && !name.ends_with('.')
        && !name
            .chars()
            .any(|c| c.is_control() || "\\/:*?\"<>|".contains(c))
        && !matches!(
            stem.as_str(),
            "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
        )
        && !((stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.chars().count() == 4
            && stem.ends_with(char::is_numeric))
}
impl Session {
    pub fn create(host: Ipv4Addr, port: u16, paths: &[PathBuf]) -> io::Result<Self> {
        let mut files = vec![];
        for p in paths {
            let meta = p.symlink_metadata()?;
            if !meta.is_file() {
                return Err(Error::other("Only regular files can be sent"));
            }
            let name = p
                .file_name()
                .and_then(|n| n.to_str())
                .ok_or_else(|| Error::other("Unsupported filename"))?;
            files.push(Entry {
                name: name.into(),
                size: meta.len(),
            });
        }
        let total = files
            .iter()
            .try_fold(0u64, |sum, f| sum.checked_add(f.size))
            .ok_or_else(|| Error::other("Invalid total"))?;
        let pin = 100000 + (Uuid::new_v4().as_u128() % 900000);
        let s = Self {
            v: 1,
            proto: "ftp".into(),
            host,
            port,
            sid: Uuid::new_v4().to_string(),
            user: "qrflux".into(),
            pass: Uuid::new_v4().simple().to_string(),
            code: format!("{} {:03}", pin / 1000, pin % 1000),
            exp: now() + 600,
            files,
            total,
        };
        s.validate()?;
        if serde_json::to_vec(&s)?.len() > 1800 {
            return Err(Error::other(
                "Too many filenames for one QR. Choose a smaller batch.",
            ));
        }
        Ok(s)
    }
    pub fn parse(raw: &str) -> io::Result<Self> {
        if raw.len() > 4096 {
            return Err(Error::other("QR too large"));
        }
        let s: Self =
            serde_json::from_str(raw).map_err(|_| Error::other("Invalid QRFlux session"))?;
        s.validate()?;
        Ok(s)
    }
    fn validate(&self) -> io::Result<()> {
        if self.exp <= now() {
            return Err(Error::other("Expired QR. Start a new session."));
        }
        if self.v != 1
            || self.proto != "ftp"
            || !self.host.is_private()
            || self.port < 1024
            || self.files.is_empty()
            || [&self.user, &self.pass, &self.code]
                .iter()
                .any(|s| s.is_empty() || s.len() > 128 || s.chars().any(char::is_control))
        {
            return Err(Error::other("Expected a QRFlux v1 private Wi-Fi session"));
        }
        let mut names = HashSet::new();
        if !self
            .files
            .iter()
            .all(|f| safe(&f.name) && names.insert(f.name.to_lowercase()))
        {
            return Err(Error::other("Unsupported or duplicate file names"));
        }
        if self
            .files
            .iter()
            .try_fold(0u64, |sum, f| sum.checked_add(f.size))
            != Some(self.total)
            || self.total > i64::MAX as u64
        {
            return Err(Error::other("File size mismatch"));
        }
        Ok(())
    }
}
async fn timed<T>(f: impl std::future::Future<Output = io::Result<T>>) -> io::Result<T> {
    timeout(Duration::from_secs(30), f)
        .await
        .map_err(|_| Error::other("Connection timed out"))?
}
type Control = BufReader<TcpStream>;
async fn line(c: &mut Control) -> io::Result<String> {
    let mut s = String::new();
    timed(c.take(4096).read_line(&mut s)).await?;
    if !s.ends_with('\n') {
        return Err(Error::other("Connection closed or line too long"));
    }
    Ok(s.trim_end().into())
}
async fn reply(c: &mut Control, msg: &str) -> io::Result<()> {
    timed(c.get_mut().write_all(format!("{msg}\r\n").as_bytes())).await
}
async fn pump(
    mut from: impl tokio::io::AsyncRead + Unpin,
    mut to: impl tokio::io::AsyncWrite + Unpin,
    size: u64,
    p: &Progress,
) -> io::Result<()> {
    let mut buf = vec![0u8; 65536];
    let mut left = size;
    while left > 0 {
        let n = timed(from.read(&mut buf[..left.min(65536) as usize])).await?;
        if n == 0 {
            return Err(Error::other("Transfer ended early"));
        }
        timed(to.write_all(&buf[..n])).await?;
        left -= n as u64;
        p.lock().unwrap().bytes += n as u64;
    }
    timed(to.flush()).await
}
