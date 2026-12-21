#!/bin/bash
# Build a public, ad-hoc signed Apple Silicon preview in an isolated directory.
set -euo pipefail
cd "$(dirname "$0")/.."
[[ $(uname -sm) == 'Darwin arm64' && $# == 2 ]] || {
  echo 'On Apple silicon, use bash release/macos.sh VERSION NEW_OUTPUT_DIR' >&2; exit 2;
}
export MACOSX_DEPLOYMENT_TARGET=13.0 COPYFILE_DISABLE=1
unset CARGO_TARGET_DIR PCBCRAFT_SUITE_LIBRARY_RECEIPT PCBCRAFT_LIBRARY_HOME PCBCRAFT_SPICE_LIBRARY CIRCUITCRAFT_BIN EMCRAFT_BIN
name=PCBCraft
version=$1
base=$(cargo metadata --no-deps --locked --format-version 1 | python3 -c 'import json,sys; print(next(p["version"] for p in json.load(sys.stdin)["packages"] if p["name"]=="pcb-cli"))')
[[ ${version%-preview.*} == "$base" && $version =~ ^[0-9]+\.[0-9]+\.[0-9]+-preview\.[1-9][0-9]*$ ]] || {
  echo "Expected $base-preview.N" >&2; exit 2;
}
mkdir -p "$2"
output=$(cd "$2" && pwd -P)
[[ -z $(ls -A "$output") ]] || { echo 'Output must be empty' >&2; exit 1; }
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
pkg="$stage/$name"
mkdir -p "$pkg"/{bin,examples}
# Keep the signed product separate from build tools, caches and user data.
cp LICENSE THIRD_PARTY_NOTICES.md INSTALL.md "$pkg/"
cp -R third-party "$pkg/"
printf '%s %s\nhttps://github.com/xingxingRealzyx/pcbcraft-public/tree/%s\n' \
  "$name" "$version" "$(git rev-parse HEAD)" > "$pkg/SOURCE.txt"
cp docs/examples/routing.ndjson release/first-board.sh "$pkg/examples/"
chmod 644 "$pkg/examples/first-board.sh"
mkdir -p "$pkg/crates/pcb-render/assets"
cp crates/pcb-render/assets/NEWSTROKE-LICENSE.txt "$pkg/crates/pcb-render/assets/"
solver=$(cat release/circuitcraft.commit)
[[ "$solver" =~ ^[0-9a-f]{40}$ ]]
git init -q "$stage/solver"
git -C "$stage/solver" fetch --quiet --depth 1 https://github.com/xingxingRealzyx/circuitcraft.git "$solver"
git -C "$stage/solver" checkout --quiet --detach "$solver"
[[ $(git -C "$stage/solver" rev-parse HEAD) == "$solver" ]]
(cd "$stage/solver" && cargo build --locked --release)
mkdir "$pkg/CircuitCraft-licenses"
cp -R "$stage/solver"/{LICENSE,THIRD_PARTY_NOTICES.md,third-party} "$pkg/CircuitCraft-licenses/"
echo "Bundled CircuitCraft https://github.com/xingxingRealzyx/circuitcraft/tree/$solver" >> "$pkg/SOURCE.txt"
cp "$stage/solver/target/release/circuitcraft" "$pkg/bin/"
cp "$stage/solver/examples/orion-reset.cir" "$pkg/examples/"
npm ci --prefix frontend --no-audit --no-fund
cargo build --locked --release -p pcb-cli --bin pcb
(cd crates/pcb-app && ../../frontend/node_modules/.bin/tauri build --features desktop --bundles app --ci -- --locked)
cp target/release/pcb "$pkg/bin/"
cp -R target/release/bundle/macos/PCBCraft.app "$pkg/"
app="$pkg/PCBCraft.app"
for binary in "$pkg"/bin/*; do
  codesign --force --sign - "$binary"
done
cp "$pkg/bin/circuitcraft" "$app/Contents/MacOS/"
codesign --force --sign - "$app"
[[ -z $(find "$pkg" -type l -print -quit) ]] || { echo 'No symlinks permitted' >&2; exit 1; }
zip="$name-$version-macos-arm64.zip"
ditto -c -k --keepParent --norsrc --noextattr --noqtn "$pkg" "$stage/$zip"
ditto -x -k "$stage/$zip" "$stage/verify"
installed="$stage/verify/$name"
while IFS= read -r -d '' file; do
  if [[ -x "$file" ]]; then
    [[ $(lipo -archs "$file") == arm64 ]]
    xcrun vtool -show-build "$file" | awk '$1=="minos"{ok=1; if ($2+0 > 13) exit 1} END {if (!ok) exit 1}'
    codesign --verify --strict "$file"
  fi
done < <(find "$installed" -type f -print0)
codesign --verify --strict --deep "$installed/$name.app"
# Run only the re-extracted payload with an empty home directory.
mkdir "$stage/home"
(
  export HOME="$stage/home" GIT_TERMINAL_PROMPT=0
  cd "$installed"
  bin/pcb parts inspect --part-id R_0603_10K > "$stage/part.json"
  grep -q R_0603_10K "$stage/part.json"
  sh examples/first-board.sh ./bin/pcb examples/routing.ndjson "$stage/First board"
  bin/circuitcraft solve examples/orion-reset.cir > "$stage/reset.json"
  grep -q circuitcraft.result "$stage/reset.json"
  cmp bin/circuitcraft PCBCraft.app/Contents/MacOS/circuitcraft
)
(cd "$stage" && shasum -a 256 "$zip" > SHA256SUMS && shasum -a 256 -c SHA256SUMS)
mv "$stage/$zip" "$stage/SHA256SUMS" "$output/"
