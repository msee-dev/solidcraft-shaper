#!/usr/bin/env sh
# Builds each folder in packages/ into dist/<id>/ (with tests) and dist/<id>.zip (installable).
# The packages share one component. Needs Rust with the wasm32-unknown-unknown target, wasm-tools
# and python3.
set -eu
cd "$(dirname "$0")/.."

cargo build --release --lib --target wasm32-unknown-unknown
rm -rf dist
mkdir dist
"${WASM_TOOLS:-wasm-tools}" component new \
  "${CARGO_TARGET_DIR:-target}/wasm32-unknown-unknown/release/shaper_origin.wasm" -o dist/plugin.wasm
for package in packages/*/; do
  id=$(python3 -c 'import json, sys; print(json.load(open(sys.argv[1]))["id"])' "$package/plugin.json")
  out="dist/$id"
  cp -R "$package" "$out"
  cp dist/plugin.wasm README.md LICENSE "$out/"
  cp tests/designs/*.sc "$out/tests/"
  (cd "$out" && python3 -m zipfile -c "../$id.zip" plugin.json plugin.wasm README.md LICENSE assets)
  echo "Built $out.zip"
done
rm dist/plugin.wasm
