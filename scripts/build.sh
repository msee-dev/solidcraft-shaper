#!/usr/bin/env sh
# Builds each plugin in packages/ into dist/<name>/ (package folder with tests) and
# dist/<name>.zip (installable).
# Needs Rust with the wasm32-unknown-unknown target, wasm-tools and python3.
set -eu
cd "$(dirname "$0")/.."
target="${CARGO_TARGET_DIR:-target}"

build() {
  name="$1"
  shift
  out="dist/$name"
  cargo build --release --lib --target wasm32-unknown-unknown --target-dir "$target/$name" "$@"
  rm -rf "$out" "$out.zip"
  mkdir -p "$out"
  "${WASM_TOOLS:-wasm-tools}" component new \
    "$target/$name/wasm32-unknown-unknown/release/shaper_origin.wasm" -o "$out/plugin.wasm"
  cp README.md LICENSE "$out/"
  cp -R "packages/$name/." "$out/"
  cp tests/designs/*.sc "$out/tests/"
  (cd "$out" && python3 -m zipfile -c "../$name.zip" plugin.json plugin.wasm README.md LICENSE assets)
  echo "Built $out and $out.zip"
}

build shaper-origin &
first=$!
build cutter-check --features cutter-check
wait "$first"
