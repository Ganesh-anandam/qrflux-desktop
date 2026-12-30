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
pub async fn serve(
    listener: TcpListener,
    s: &Session,
    files: Vec<tokio::fs::File>,
    p: Progress,
) -> io::Result<()> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(s.exp.saturating_sub(now()));
    let mut c=tokio::time::timeout_at(deadline,async{
        loop {
            let (socket,peer)=listener.accept().await?;
            if !matches!(peer.ip(),std::net::IpAddr::V4(ip) if ip.is_private()||cfg!(test)&&ip.is_loopback()){continue}
            let mut c=BufReader::new(socket);
            let auth=async {
                reply(&mut c,"220 QRFlux ready").await?;
                let mut user=false;
                for _ in 0..8 {
                    let cmd=line(&mut c).await?;
                    match cmd.split_once(' '){
                        Some(("USER",u))=>{user=u==s.user;reply(&mut c,"331 Password required").await?;}
                        Some(("PASS",pw)) if user && pw==s.pass=>{reply(&mut c,"230 Logged in").await?;return Ok::<_,Error>(())}
                        Some(("PASS",_))=>{reply(&mut c,"530 Login failed").await?;break}
                        _=>reply(&mut c,"502 Not supported").await?,
                    }
                }
                Err(Error::other("Not authenticated"))
            };
            if matches!(timeout(Duration::from_secs(10),auth).await,Ok(Ok(()))){return Ok::<_,Error>(c)}
        }
    }).await.map_err(|_|Error::other("QR expired"))??;
    drop(listener);
    let ip = c.get_ref().local_addr()?.ip();
    let peer = c.get_ref().peer_addr()?.ip();
    let mut data = None;
    let mut files: Vec<_> = files.into_iter().map(Some).collect();
    loop {
        let cmd = line(&mut c).await?;
        let (verb, arg) = cmd.split_once(' ').unwrap_or((&cmd, ""));
        let entry = s
            .files
            .iter()
            .position(|f| f.name == arg.trim_start_matches('/'));
        match verb {
            "PASV" | "EPSV" => {
                let l = TcpListener::bind((ip, 0)).await?;
                let port = l.local_addr()?.port();
                let msg = if verb == "PASV" {
                    format!(
                        "227 Entering Passive Mode ({},{},{})",
                        ip.to_string().replace('.', ","),
                        port / 256,
                        port % 256
                    )
                } else {
                    format!("229 Entering Extended Passive Mode (|||{port}|)")
                };
                data = Some(l);
                reply(&mut c, &msg).await?
            }
            "RETR" | "LIST" | "NLST" => {
                let Some(l) = data.take() else {
                    reply(&mut c, "425 Use PASV").await?;
                    continue;
                };
                if verb == "RETR" && !entry.is_some_and(|i| files[i].is_some()) {
                    reply(&mut c, "550 Not shared").await?;
                    continue;
                }
                reply(&mut c, "150 Opening data channel").await?;
                let (mut d, remote) = timed(l.accept()).await?;
                if remote.ip() != peer {
                    return Err(Error::other("Data peer mismatch"));
                }
                if verb == "RETR" {
                    let i = entry.unwrap();
                    p.lock().unwrap().message = format!("Sending {}", s.files[i].name);
                    pump(files[i].take().unwrap(), &mut d, s.files[i].size, &p).await?;
                } else {
                    for f in &s.files {
                        let row = if verb == "LIST" {
                            format!(
                                "-rw-r--r-- 1 owner group {} Jan 01 00:00 {}\r\n",
                                f.size, f.name
                            )
                        } else {
                            format!("{}\r\n", f.name)
                        };
                        timed(d.write_all(row.as_bytes())).await?;
                    }
                }
                d.shutdown().await?;
                drop(d);
                reply(&mut c, "226 Transfer complete").await?;
                if files.iter().all(Option::is_none) {
                    break;
                }
            }
            "SIZE" => {
                if let Some(i) = entry {
                    reply(&mut c, &format!("213 {}", s.files[i].size)).await?
                } else {
                    reply(&mut c, "550 Not shared").await?
                }
            }
            "PWD" => reply(&mut c, "257 \"/\"").await?,
            "TYPE" | "NOOP" | "OPTS" => reply(&mut c, "200 OK").await?,
            "CWD" | "CDUP" => reply(&mut c, "250 OK").await?,
            "SYST" => reply(&mut c, "215 UNIX Type: L8").await?,
            "FEAT" => reply(&mut c, "211-Features:\r\n UTF8\r\n SIZE\r\n211 End").await?,
            "QUIT" => {
                reply(&mut c, "221 Bye").await?;
                return Err(Error::other("Receiver disconnected"));
            }
            _ => reply(&mut c, "502 Not supported").await?,
        }
    }
    // Some Android clients query the size after the download, before QUIT.
    p.lock().unwrap().message = "Finishing transfer".into();
    let _ = timeout(Duration::from_secs(3), async {
        while let Ok(cmd) = line(&mut c).await {
            if cmd == "QUIT" {
                reply(&mut c, "221 Bye").await?;
                break;
            }
            if let Some(f) = s.files.iter().find(|f| cmd == format!("SIZE {}", f.name)) {
                reply(&mut c, &format!("213 {}", f.size)).await?
            } else {
                reply(&mut c, "200 OK").await?
            }
        }
        Ok::<_, Error>(())
    })
    .await;
    Ok(())
}

async fn expect(c: &mut Control, codes: &[&str]) -> io::Result<String> {
    let s = line(c).await?;
    if codes.iter().any(|code| s.starts_with(code)) {
        Ok(s)
    } else {
        Err(Error::other(
            "Phone declined the request. Check pairing and retry.",
        ))
    }
}
fn passive_port(msg: &str) -> io::Result<u16> {
    let fields = msg
        .split_once('(')
        .and_then(|(_, s)| s.split_once(')'))
        .map(|(s, _)| s)
        .unwrap_or("");
    let bytes: Vec<_> = fields
        .split(',')
        .filter_map(|n| n.trim().parse::<u8>().ok())
        .collect();
    if let [_, _, _, _, hi, lo] = bytes.as_slice() {
        let port = u16::from_be_bytes([*hi, *lo]);
        if port >= 1024 {
            return Ok(port);
        }
    }
    Err(Error::other("Invalid data port"))
}
pub async fn receive(s: &Session, base: &Path, p: Progress) -> io::Result<PathBuf> {
    if now() >= s.exp {
        return Err(Error::other("QR expired"));
    }
    let mut c = BufReader::new(timed(TcpStream::connect((s.host, s.port))).await?);
    expect(&mut c, &["220 "]).await?;
    reply(&mut c, &format!("USER {}", s.user)).await?;
    expect(&mut c, &["331 "]).await?;
    reply(&mut c, &format!("PASS {}", s.pass)).await?;
    expect(&mut c, &["230 "]).await?;
    reply(&mut c, "TYPE I").await?;
    expect(&mut c, &["200 "]).await?;
    let dest = tempfile::Builder::new()
        .prefix("QRFlux-")
        .tempdir_in(base)?;
    for f in &s.files {
        p.lock().unwrap().message = format!("Receiving {}", f.name);
        reply(&mut c, "PASV").await?;
        let port = passive_port(&expect(&mut c, &["227 "]).await?)?;
        // Only the QR host may supply data, irrespective of the address in the PASV response.
        let mut d = timed(TcpStream::connect((s.host, port))).await?;
        reply(&mut c, &format!("RETR {}", f.name)).await?;
        expect(&mut c, &["150 ", "125 "]).await?;
        let mut out = tokio::fs::File::create_new(dest.path().join(&f.name)).await?;
        pump(&mut d, &mut out, f.size, &p).await?;
        if timed(d.read(&mut [0u8; 1])).await? != 0 {
            return Err(Error::other("Size exceeds QR metadata"));
        }
        expect(&mut c, &["226 "]).await?;
    }
    let _ = reply(&mut c, "QUIT").await;
    Ok(dest.keep())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn android_payload_and_filename_checks() {
        let raw = serde_json::json!({"v":1,"proto":"ftp","host":"192.168.1.88","port":2121,"exp":now()+60,"user":"user_1","pass":"test-only","code":"123 456","files":[{"name":"notes.txt","id":"1","size":5,"category":"document","mimeType":"text/plain"}],"total":5});
        assert!(Session::parse(&raw.to_string()).is_ok());
        for name in [
            "../evil",
            "a\\b",
            "CON.txt",
            "data:stream",
            "a\r\nb",
            "file.",
        ] {
            assert!(!safe(name))
        }
        for (field, val) in [
            ("host", serde_json::json!("8.8.8.8")),
            ("exp", 0.into()),
            ("total", 1.into()),
            ("user", "test\r\n".into()),
        ] {
            let mut bad = raw.clone();
            bad[field] = val;
            assert!(Session::parse(&bad.to_string()).is_err());
        }
    }
    #[tokio::test]
    async fn offline_batch() {
        let dir = tempfile::tempdir().unwrap();
        let paths = vec![
            dir.path().join("first file.txt"),
            dir.path().join("photo.png"),
            dir.path().join("empty.txt"),
        ];
        for (path, data) in paths
            .iter()
            .zip([b"hello".to_vec(), vec![7; 150000], vec![]])
        {
            std::fs::write(path, data).unwrap()
        }
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut s = Session::create(
            Ipv4Addr::new(192, 168, 1, 4),
            listener.local_addr().unwrap().port(),
            &paths,
        )
        .unwrap();
        s.host = Ipv4Addr::LOCALHOST;
        let mut files = vec![];
        for path in &paths {
            files.push(tokio::fs::File::open(path).await.unwrap())
        }
        let send = serve(listener, &s, files, Progress::default());
        let recv = async {
            let mut bad = s.clone();
            bad.pass = "wrong".into();
            assert!(receive(&bad, dir.path(), Progress::default())
                .await
                .is_err());
            receive(&s, dir.path(), Progress::default()).await.unwrap()
        };
        let (result, folder) = tokio::join!(send, recv);
        result.unwrap();
        for path in paths {
            assert_eq!(
                std::fs::read(folder.join(path.file_name().unwrap())).unwrap(),
                std::fs::read(path).unwrap()
            )
        }
    }
}
#[cfg(test)]
mod android_interop {
    use super::*;
    use std::process::{Command, Stdio};
    #[tokio::test]
    #[ignore = "Requires the Android Dart fixture in QRFLUX_INTEROP"]
    async fn android_in_both_directions() {
        let root = std::env::var("QRFLUX_INTEROP").unwrap();
        let dir = tempfile::tempdir().unwrap();
        let paths = [
            dir.path().join("sample file.txt"),
            dir.path().join("photo.png"),
        ];
        std::fs::write(&paths[0], b"hello").unwrap();
        std::fs::write(&paths[1], vec![67; 170000]).unwrap();
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut s = Session::create(
            Ipv4Addr::new(192, 168, 1, 1),
            l.local_addr().unwrap().port(),
            &paths,
        )
        .unwrap();
        s.host = Ipv4Addr::LOCALHOST;
        let start = |mode: &str| {
            let mut child = Command::new("dart")
                .current_dir(&root)
                .arg("check.dart")
                .arg(mode)
                .arg(dir.path())
                .stdin(Stdio::piped())
                .spawn()
                .unwrap();
            serde_json::to_writer(child.stdin.take().unwrap(), &s).unwrap();
            child
        };
        let mut files = vec![];
        for path in &paths {
            files.push(tokio::fs::File::open(path).await.unwrap())
        }
        let mut client = start("get");
        let sent = timeout(
            Duration::from_secs(25),
            serve(l, &s, files, Progress::default()),
        )
        .await;
        if !matches!(sent, Ok(Ok(()))) {
            let _ = client.kill();
        }
        assert!(client.wait().unwrap().success(), "{sent:?}");
        sent.unwrap().unwrap();
        for path in &paths {
            assert_eq!(
                std::fs::read(path).unwrap(),
                std::fs::read(dir.path().join(format!(
                    "out-{}",
                    path.file_name().unwrap().to_str().unwrap()
                )))
                .unwrap()
            )
        }
        let mut server = start("send");
        for _ in 0..100 {
            if dir.path().join("ready").exists() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let received = receive(&s, dir.path(), Progress::default()).await;
        let _ = server.kill();
        let _ = server.wait();
        let folder = received.unwrap();
        for path in paths {
            assert_eq!(
                std::fs::read(&path).unwrap(),
                std::fs::read(folder.join(path.file_name().unwrap())).unwrap()
            )
        }
    }
}
