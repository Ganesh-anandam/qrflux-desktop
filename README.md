# QRFlux Desktop

A Windows companion for [QRFlux Android](https://github.com/Ganesh-anandam/qrflux). This is a development scaffold. The file picker builds a local queue and does not upload files. Pairing and file transfer are not implemented.

## Cloud development

1. Check your personal [billing usage](https://github.com/settings/billing/usage) and [budgets](https://github.com/settings/billing/budgets). Only proceed if Codespaces compute and storage are covered by remaining included usage and overages are blocked. Do not enable paid usage.
2. In this repository choose Code → Codespaces → New with options. Choose the smallest 2-core machine and the main branch. Do not enable prebuilds.
3. Wait for the dev container setup to finish. Run `npm run dev` and open port 1420 in the Ports panel. Keep the port private. Use sample files, never sensitive data or a live pairing code.
4. Run `npm run build` and `cargo test --manifest-path src-tauri/Cargo.toml`. The browser does not run native Tauri commands.
5. Push your changes, stop the codespace when idle and delete it when done. Stopped environments still consume storage.

## Cloud checks

[GitHub Actions](https://github.com/Ganesh-anandam/qrflux-desktop/actions) uses standard hosted runners in this public repository. No larger runners, paid services, uploaded artifacts or deployment secrets are configured. Windows checks compile the React UI, test Rust and build an unsigned debug NSIS installer. The installer is checked on the runner and discarded. A public release is a separate decision.

## Desktop scope

- React and TypeScript provide the selection queue and an optional native engine check.
- Tauri 2 runs the Windows shell. Tokio runs a blocking SQLite initialization off the UI thread.
- The local SQLite schema only stores aggregate transfer history. No transfers are recorded by this preview.
- The synthetic fixture uses the metadata shape from QRFlux's `bin/server.dart`. The parser checks version, expiry, protocol, port and byte totals. This is not an authentication or networking implementation.
- Next steps are session pairing, transport security review, cancellation and a real Android/Windows test on the same Wi-Fi. Do not expose FTP through a public forwarded port.

No laptop compiler installation is required for this workflow.
