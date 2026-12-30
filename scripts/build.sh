#!/usr/bin/env sh
# Builds dist/shaper-origin/ (package folder with tests) and dist/shaper-origin.zip (installable).
# Needs Rust with the wasm32-unknown-unknown target, wasm-tools and python3.
set -eu
cd "$(dirname "$0")/.."
id=shaper-origin
out="dist/$id"

cargo build --release --lib --target wasm32-unknown-unknown
rm -rf "$out" "$out.zip"
mkdir -p "$out"
"${WASM_TOOLS:-wasm-tools}" component new \
  "${CARGO_TARGET_DIR:-target}/wasm32-unknown-unknown/release/shaper_origin.wasm" -o "$out/plugin.wasm"
cp plugin.json README.md LICENSE "$out/"
cp -R assets tests "$out/"
(cd "$out" && python3 -m zipfile -c "../$id.zip" plugin.json plugin.wasm README.md LICENSE assets)
echo "Built $out and $out.zip"
