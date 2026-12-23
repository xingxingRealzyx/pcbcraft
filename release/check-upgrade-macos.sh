#!/bin/bash
# Exercise two trusted local builds in a disposable installation. Never move,
# sign, open, or replace bundles from the caller's original locations.
set -euo pipefail
[[ $(uname -s) = Darwin && $# = 4 ]] || {
  echo 'Usage: bash release/check-upgrade-macos.sh OLD.app OLD_PCB NEW.app NEW_PCB' >&2
  exit 2
}
repo=$(cd "$(dirname "$0")/.." && pwd -P)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
export HOME="$tmp/home" USERPROFILE="$tmp/home" GIT_TERMINAL_PROMPT=0
mkdir "$HOME"
unset PCBCRAFT_SUITE_LIBRARY_RECEIPT PCBCRAFT_LIBRARY_HOME PCBCRAFT_SPICE_LIBRARY \
  CIRCUITCRAFT_BIN EMCRAFT_BIN PCBCRAFT_PREFERENCES
verify_payload() {
  local application="$1/PCBCraft.app"
  [[ -f "$application/Contents/MacOS/pcb-app" && -x "$1/pcb" ]] || return 1
  [[ $(/usr/libexec/PlistBuddy -c 'Print :CFBundleIdentifier' "$application/Contents/Info.plist") = cc.doublexing.pcbcraft ]] || return 1
  codesign --verify --strict --deep "$application" && codesign --verify --strict "$1/pcb"
}
stage_payload() {
  mkdir "$1"
  ditto "$2" "$1/PCBCraft.app"
  cp "$3" "$1/pcb"
  verify_payload "$1"
}
# Hash every file to verify that rollback restores both the GUI and CLI.
fingerprint() {
  (cd "$1" && find . -type f -exec shasum -a 256 {} + | LC_ALL=C sort | shasum -a 256)
}
read_training_board() {
  (cd "$tmp/board" && "$tmp/current/pcb" design --batch --fail-fast >/dev/null <<'JSONL'
{"method":"document.open","params":{"path":"First.PcbDoc"}}
{"method":"board.drc","expect":{"/valid":true,"/unconnected_count":0}}
{"method":"board.connectivity","expect":{"/fully_connected":true,"/unconnected_count":0}}
JSONL
  )
  shasum -a 256 -c "$tmp/board.sha"
}
stage_payload "$tmp/current" "$1" "$2"
prior=$(fingerprint "$tmp/current")
sh "$repo/release/first-board.sh" "$tmp/current/pcb" "$repo/docs/examples/routing.ndjson" "$tmp/board"
shasum -a 256 "$tmp/board/First.PcbDoc" > "$tmp/board.sha"
stage_payload "$tmp/candidate" "$3" "$4"
[[ $(fingerprint "$tmp/candidate") != "$prior" ]] || { echo 'Provide distinct builds.' >&2; exit 1; }
ditto "$tmp/candidate" "$tmp/bad"
printf '\0' >> "$tmp/bad/PCBCraft.app/Contents/MacOS/pcb-app"
if verify_payload "$tmp/bad" 2>/dev/null; then
  echo 'Modified bundle passed verification.' >&2; exit 1
fi
[[ $(fingerprint "$tmp/current") = "$prior" ]]
echo 'Modified candidate rejected. Active build intact.'
mv "$tmp/current" "$tmp/previous"
mv "$tmp/candidate" "$tmp/current"
verify_payload "$tmp/current"
read_training_board
echo 'Upgrade verified. Original board still passes DRC and connectivity.'
mv "$tmp/current" "$tmp/retired"
mv "$tmp/previous" "$tmp/current"
verify_payload "$tmp/current"
[[ $(fingerprint "$tmp/current") = "$prior" ]]
read_training_board
echo 'Rollback verified. Original bundle, CLI and board restored byte for byte.'
