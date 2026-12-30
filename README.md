# QRFlux Desktop

Windows companion for [QRFlux Android](https://github.com/Ganesh-anandam/qrflux). Development preview built with Rust, Tauri 2, Tokio, React and TypeScript. Transfers run directly on a private IPv4 network. No account, relay or internet connection is needed for pairing or file data.

## Try it on a trusted network

Use the native desktop build and your phone on the same home Wi-Fi or private hotspot. Start with a disposable text file. Keep QRFlux open on both devices. Check that their clocks agree.

- **PC → Android** — On desktop choose Send, select the PC's Wi-Fi IPv4 address and pick files. Open Receive on Android, scan the desktop QR and compare the six digits before continuing. Pair within ten minutes. Windows may prompt for network access. Only allow the app on a trusted private network.
- **Android → PC** — On Android choose Send and select files. On desktop choose Receive, scan the phone's QR with the webcam or open a PNG/JPEG of it locally. Compare the digits, device address and filenames. Pick a destination folder. A successful batch is saved in a new QRFlux- subfolder.
- **Troubleshooting** — Avoid VPN addresses, guest networks and access points with client isolation. Check private network firewall permissions for the app (TCP 2121 plus passive data sockets). Never forward these ports to the internet. For a dense QR, try fewer files. After disconnecting, start a new session.

## Limits and privacy

Android v1 uses unencrypted FTP. The QR contains temporary credentials. Keep it private. The Android sender in the inspected source accepts login without validating the password. Use only a trusted network and avoid sensitive files. A matching display code alone does not provide encryption or authenticated integrity.

The desktop sender serves only selected file handles to a single authenticated client. No folder browsing or uploads. The receiver checks names and lengths and uses a new temporary directory until the batch finishes. No resume, encrypted transport or checksum exchange. Successful batches record time, file count and byte count locally in SQLite. Device testing is still required for webcam permissions, Windows firewall and Android storage.

## Cloud development

Check [usage](https://github.com/settings/billing/usage) and [budgets](https://github.com/settings/billing/budgets) before starting a two-core Codespace. Keep paid overages disabled. Stop when idle. Stopped workspaces still use storage.

Run `npm ci`, `npm run tauri -- icon app-icon.svg`, `npm run build`, `node --test qr.test.mjs` and `cargo test --locked --manifest-path src-tauri/Cargo.toml`. The browser preview (`npm run dev`, private port 1420) cannot access the native transfer engine or your home LAN.

For the optional Linux interoperability test, install Dart in the development environment and run `bash interop/test.sh /path/to/qrflux` with a trusted Android checkout. This copies the Dart server into a temporary directory with loopback binding and uses ftpconnect 3.0.0 for the Android receiver. Only generated files are exchanged. Reference Android revision [10d145a](https://github.com/Ganesh-anandam/qrflux/commit/10d145a651e6399f6af4fb2283e8c878aecdd1e5).

[Windows CI](https://github.com/Ganesh-anandam/qrflux-desktop/actions) checks an unsigned NSIS debug installer on a standard public runner. No persistent build uploads or public release are configured. To package on a Windows build machine with Tauri prerequisites, run `npm run tauri -- build --bundles nsis` after installing dependencies and generating the icon.
