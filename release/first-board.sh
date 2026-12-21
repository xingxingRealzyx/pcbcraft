#!/bin/sh
# Build the bundled training board only.
set -eu
umask 077
[ "$#" -eq 3 ] || { echo 'Usage: sh first-board.sh <pcb> <routing.ndjson> <new-or-empty-folder>' >&2; exit 2; }
pcb=$(command -v "$1") || { echo 'Cannot find the pcb executable.' >&2; exit 2; }
case "$pcb" in /*) ;; *) pcb=$PWD/$pcb ;; esac
[ -x "$pcb" ] && [ -f "$pcb" ] || { echo 'Expected an executable path.' >&2; exit 2; }
[ -f "$2" ] || { echo 'Missing routing.ndjson.' >&2; exit 2; }
case "$3" in '') exit 2 ;; /*) out=$3 ;; *) out=$PWD/$3 ;; esac
[ ! -L "$out" ] || { echo 'Refusing a linked output folder.' >&2; exit 2; }
mkdir -p "$out"
contents=$(ls -A "$out")
[ -z "$contents" ] || { echo 'Choose a new or empty folder.' >&2; exit 2; }

# Batch instructions can write files. Verify the copy we actually execute.
set -C
cat < "$2" > "$out/routing.ndjson"
cd "$out"
echo '72f8ed549b101ec1af1c01b5f8609f03fc1a8cc5a9c6b8ae5d9c1d9ab260f172  routing.ndjson' | shasum -a 256 -c -
{
    cat routing.ndjson
    printf '\n%s\n' '{"method":"document.save_as","params":{"path":"First.PcbDoc"}}'
} | "$pcb" design --batch --fail-fast > steps.jsonl
[ "$(wc -l < steps.jsonl | tr -d ' ')" = 8 ]
[ -s First.PcbDoc ] && [ -s fabrication/manifest.json ] || exit 1
set -- fabrication/*.gbr
[ "$#" = 6 ] || { echo 'Expected six training Gerbers.' >&2; exit 1; }
for layer in "$@"; do [ -s "$layer" ] || exit 1; done
"$pcb" design --batch --fail-fast > checks.jsonl <<'JSONL'
{"method":"document.open","params":{"path":"First.PcbDoc"}}
{"method":"board.drc","expect":{"/valid":true,"/unconnected_count":0}}
{"method":"board.connectivity","expect":{"/fully_connected":true,"/unconnected_count":0}}
JSONL
printf '%s\n' 'First.PcbDoc · DRC OK · 0 airwires · 6 training Gerbers in fabrication/' 'Training only. No manufacturing approval.'
