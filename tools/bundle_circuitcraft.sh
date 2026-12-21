#!/bin/bash
# Package the native macOS app with the independently built CircuitCraft CLI.
# Do not make developer or CI builds depend on a second checkout.
set -euo pipefail
cd "$(dirname "$0")/.."
root="$PWD"
solver="${CIRCUITCRAFT_BIN:-$root/../circuitcraft/target/release/circuitcraft}"
if [[ "$solver" != /* || ! -x "$solver" || ! -f "$solver" ]]; then
    echo '请先构建 CircuitCraft，或用 CIRCUITCRAFT_BIN 指定可执行文件的绝对路径。' >&2
    exit 1
fi
"$solver" --version
host="$(rustc -vV | awk '/^host:/{print $2}')"
mkdir -p "$root/target"
stage="$(mktemp -d "$root/target/circuit-bundle.XXXXXXXX")"
trap 'rm -rf "$stage"' EXIT
cp "$solver" "$stage/circuitcraft-$host"
config="$(node -e 'console.log(JSON.stringify({bundle:{externalBin:[process.argv[1]]}}))' "$stage/circuitcraft")"
cd crates/pcb-app
tauri=../../frontend/node_modules/.bin/tauri
"$tauri" build --features desktop --no-bundle --ci
"$tauri" bundle --features desktop --bundles app --ci --config "$config"
app="${CARGO_TARGET_DIR:-$root/target}/release/bundle/macos/PCBCraft.app"
codesign --verify --deep --strict "$app"
"$app/Contents/MacOS/circuitcraft" --version
