#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
source_file="${1:?Supply path to QRFlux Android checkout}/lib/services/ftp/stream_ftp_server.dart"
test -f "$source_file"
export QRFLUX_INTEROP="$(mktemp -d)"
trap 'rm -f "$QRFLUX_INTEROP/server.dart" "$QRFLUX_INTEROP/check.dart" "$QRFLUX_INTEROP/pubspec.yaml" "$QRFLUX_INTEROP/pubspec.lock"' EXIT
sed 's/InternetAddress.anyIPv4/InternetAddress.loopbackIPv4/g' "$source_file" > "$QRFLUX_INTEROP/server.dart"
cp interop/check.dart interop/pubspec.yaml "$QRFLUX_INTEROP/"
(cd "$QRFLUX_INTEROP" && dart pub get)
cargo test --manifest-path src-tauri/Cargo.toml --locked android_in_both_directions -- --ignored
