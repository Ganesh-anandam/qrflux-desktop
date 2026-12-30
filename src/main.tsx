import { useState } from "react";
import { createRoot } from "react-dom/client";
import { invoke, isTauri } from "@tauri-apps/api/core";
import logo from "../app-icon.svg";
import "./style.css";

function App() {
  const [files, setFiles] = useState<File[]>([]);
  const [status, setStatus] = useState("");
  const add = (list: FileList | null) => {
    if (list) setFiles(previous => [...previous, ...Array.from(list)]);
  };
  async function check() {
    setStatus("Checking…");
    try {
      setStatus(await invoke<string>("check_engine"));
    } catch {
      setStatus("Check failed. Verify the app can write to local storage.");
    }
  }
  return <main>
    <header><img src={logo} alt="" width="34" />QRFlux <small>{isTauri() ? "Windows" : "Browser preview"}</small></header>
    <h1>Prepare a transfer</h1>
    <p>Choose files to review before pairing. This preview keeps everything on your device.</p>
    <section onDragOver={event => event.preventDefault()} onDrop={event => {
      event.preventDefault();
      add(event.dataTransfer.files);
    }}>
      <label>Choose files<input type="file" multiple onChange={event => {
        add(event.currentTarget.files);
        event.currentTarget.value = "";
      }} /></label>
      <p>or drop files here</p>
    </section>
    <header aria-live="polite">{files.length} selected <small>{files.reduce((n, file) => n + file.size, 0).toLocaleString()} bytes</small></header>
    {files.map((file, i) => <div className="row" key={i}>
      <span>{file.name}</span>
      <button aria-label={"Remove " + file.name} onClick={() => setFiles(files.filter((_, index) => i !== index))}>Remove</button>
    </div>)}
    <footer>Pairing and file delivery are still in development.</footer>
    {isTauri() && <><button onClick={check}>Check desktop engine</button><p role="status">{status}</p></>}
  </main>;
}

createRoot(document.getElementById("root")!).render(<App />);
