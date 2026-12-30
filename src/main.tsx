import { useEffect, useRef, useState } from "react";
import { createRoot } from "react-dom/client";
import { invoke, isTauri } from "@tauri-apps/api/core";
import QRCode from "qrcode";
import jsQR from "jsqr";
import logo from "../app-icon.svg";
import "./style.css";

type Session = {
  host: string;
  code: string;
  exp: number;
  total: number;
  files: { name: string; size: number }[];
};
type Report = {
  message: string;
  bytes: number;
  done: boolean;
  failed: boolean;
};
const native = isTauri();
function size(n: number) {
  const i = Math.min(4, Math.floor(Math.log(Math.max(n, 1)) / Math.log(1024)));
  return +(n / 1024 ** i).toFixed(1) + " " + ["B", "KB", "MB", "GB", "TB"][i];
}
function decode(source: CanvasImageSource, w: number, h: number) {
  if (!w || !h) return;
  const canvas = document.createElement("canvas");
  const scale = Math.min(1, 1600 / Math.max(w, h));
  canvas.width = w * scale;
  canvas.height = h * scale;
  const ctx = canvas.getContext("2d")!;
  ctx.drawImage(source, 0, 0, canvas.width, canvas.height);
  const frame = ctx.getImageData(0, 0, canvas.width, canvas.height);
  return jsQR(frame.data, frame.width, frame.height)?.data;
}
function Camera({
  read,
  fail,
}: {
  read: (value: string) => void;
  fail: (reason: string) => void;
}) {
  const video = useRef<HTMLVideoElement>(null);
  useEffect(() => {
    let closed = false,
      stream: MediaStream | undefined,
      timer = 0;
    const close = () => {
      closed = true;
      window.clearInterval(timer);
      stream?.getTracks().forEach((t) => t.stop());
    };
    async function start() {
      try {
        stream = await navigator.mediaDevices.getUserMedia({
          video: true,
          audio: false,
        });
        if (closed) return close();
        const el = video.current!;
        el.srcObject = stream;
        await el.play();
        if (closed) return;
        timer = window.setInterval(() => {
          const result = decode(el, el.videoWidth, el.videoHeight);
          if (result) {
            close();
            read(result);
          }
        }, 300);
      } catch {
        if (!closed) {
          close();
          fail("Camera unavailable. Allow camera access or open a QR image.");
        }
      }
    }
    void start();
    return close;
  }, [read, fail]);
  return <video ref={video} muted playsInline />;
}

function App() {
  const [send, setSend] = useState(true);
  const [ips, setIps] = useState<string[]>([]);
  const [host, setHost] = useState("");
  const [session, setSession] = useState<Session>();
  const [qr, setQr] = useState("");
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const [camera, setCamera] = useState(false);
  const [active, setActive] = useState(false);
  const [report, setReport] = useState<Report>();
  async function action(fn: () => Promise<void>) {
    setBusy(true);
    setError("");
    try {
      await fn();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }
  function refresh() {
    void action(async () => {
      const list = await invoke<string[]>("addresses");
      setIps(list);
      setHost(list[0] ?? "");
    });
  }
  useEffect(() => {
    if (native) refresh();
  }, []);
  useEffect(() => {
    if (!active) return;
    let cancelled = false,
      timer = 0;
    async function poll() {
      try {
        const next = await invoke<Report>("progress");
        if (cancelled) return;
        setReport(next);
        if (next.done) {
          setQr("");
          setSession(undefined);
          return;
        }
        timer = window.setTimeout(poll, 400);
      } catch {
        if (!cancelled)
          setError("Status unavailable. Stop this transfer and try again.");
      }
    }
    void poll();
    return () => {
      cancelled = true;
      clearTimeout(timer);
    };
  }, [active]);
  function reset() {
    void action(async () => {
      if (active) await invoke("stop");
      setActive(false);
      setReport(undefined);
      setSession(undefined);
      setQr("");
      setCamera(false);
    });
  }
  function share() {
    void action(async () => {
      const s = await invoke<Session | null>("share", { host });
      if (!s) return;
      try {
        setQr(
          await QRCode.toDataURL(JSON.stringify(s), {
            width: 600,
            margin: 4,
            errorCorrectionLevel: "M",
          }),
        );
      } catch {
        await invoke("stop");
        throw Error("Choose fewer files for a readable QR.");
      }
      setSession(s);
      setActive(true);
    });
  }
  async function inspect(raw: string) {
    setSession(await invoke<Session>("inspect", { raw }));
  }
  function openImage(file: File) {
    void action(async () => {
      const image = await createImageBitmap(file);
      try {
        const raw = decode(image, image.width, image.height);
        if (!raw) throw Error("No QR found. Try a clearer image.");
        await inspect(raw);
      } finally {
        image.close();
      }
    });
  }
  function receive() {
    void action(async () => {
      if (await invoke<boolean>("download", { raw: JSON.stringify(session) }))
        setActive(true);
    });
  }
  const locked = busy || !!session || active || camera;
  return (
    <main>
      <header>
        <img src={logo} alt="" />
        QRFlux <small>Desktop</small>
        <aside>{native ? "Local network" : "Browser preview"}</aside>
      </header>
      <section>
        <nav>
          {["Send", "Receive"].map((label, i) => (
            <button
              key={label}
              aria-pressed={send === (i === 0)}
              disabled={locked}
              onClick={() => {
                setSend(i === 0);
                setError("");
              }}
            >
              {label}
            </button>
          ))}
        </nav>
        {!native && (
          <p>
            Open QRFlux Desktop on your computer to transfer files. This preview
            cannot connect to your phone.
          </p>
        )}
        {!session && !active && (
          <>
            <h1>{send ? "Send to Android" : "Receive from Android"}</h1>
            {send ? (
              <>
                <p>
                  Choose the address on your phone’s Wi-Fi network. Then select
                  files and scan the QR with QRFlux on Android.
                </p>
                <div className="row">
                  <select
                    aria-label="Wi-Fi address"
                    disabled={busy || !host}
                    value={host}
                    onChange={(e) => setHost(e.target.value)}
                  >
                    {!host && <option>Connect to Wi-Fi</option>}
                    {ips.map((ip) => (
                      <option key={ip}>{ip}</option>
                    ))}
                  </select>
                  <button disabled={!native || busy} onClick={refresh}>
                    Refresh
                  </button>
                </div>
                <button
                  className="cta"
                  disabled={!host || busy}
                  onClick={share}
                >
                  Choose files
                </button>
              </>
            ) : (
              <>
                <p>
                  Tap Send in QRFlux on your phone. Choose files, then show the
                  QR to your computer’s camera.
                </p>
                {camera ? (
                  <>
                    <Camera
                      read={(raw) => {
                        setCamera(false);
                        void action(() => inspect(raw));
                      }}
                      fail={(msg) => {
                        setCamera(false);
                        setError(msg);
                      }}
                    />
                    <button onClick={() => setCamera(false)}>
                      Close camera
                    </button>
                  </>
                ) : (
                  <>
                    <button
                      className="cta"
                      disabled={!native || busy}
                      onClick={() => {
                        setError("");
                        setCamera(true);
                      }}
                    >
                      Scan QR code
                    </button>
                    <label>
                      Or open a QR image
                      <input
                        type="file"
                        accept="image/png,image/jpeg"
                        disabled={!native || busy}
                        onChange={(e) => {
                          const f = e.target.files?.[0];
                          if (f) openImage(f);
                          e.target.value = "";
                        }}
                      />
                    </label>
                  </>
                )}
              </>
            )}
          </>
        )}
        {session && (
          <>
            {qr && !report?.bytes && (
              <img className="qr" src={qr} alt="Scan with QRFlux on Android" />
            )}
            <h1>{session.code}</h1>
            <p>
              Match the code on both devices · {session.host} · Expires{" "}
              {new Date(session.exp * 1000).toLocaleTimeString()}
            </p>
            <details open={!send && !active}>
              <summary>
                {session.files.length} files · {size(session.total)}
              </summary>
              {session.files.map((f) => (
                <div key={f.name} className="row">
                  <bdi>{f.name}</bdi>
                  <small>{size(f.size)}</small>
                </div>
              ))}
            </details>
            {!active && (
              <button disabled={busy} className="cta" onClick={receive}>
                Choose folder &amp; receive
              </button>
            )}
            {active && !!report?.bytes && (
              <progress value={report.bytes} max={session.total || 1} />
            )}
          </>
        )}
        {report && (
          <p role="status" className={report.failed ? "error" : "status"}>
            {report.message}
          </p>
        )}
        {(session || active) && (
          <button disabled={busy} onClick={reset}>
            {report?.done
              ? "New transfer"
              : active
                ? "Stop transfer"
                : "Cancel"}
          </button>
        )}
        {error && (
          <p role="alert" className="error">
            {error}
          </p>
        )}
      </section>
      <footer>
        Use a trusted Wi-Fi network or hotspot. FTP is unencrypted. Keep pairing
        codes private.
      </footer>
    </main>
  );
}
createRoot(document.getElementById("root")!).render(<App />);
