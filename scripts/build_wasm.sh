#!/usr/bin/env bash
# ============================================================================
# NEON ORDER — Release WebAssembly Build Script
# Compiles the pure-Rust engine to `wasm32-unknown-unknown` and outputs
# static ES-module JS + WASM into `site/wasm/` for GitHub Pages / local HTTP.
# ============================================================================
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR"

echo "==> [1/3] Compiling neon-order (wasm32-unknown-unknown, --release)..."
cargo build --target wasm32-unknown-unknown --lib --release

echo "==> [2/3] Generating ES module bindings into site/wasm/..."
mkdir -p site/wasm
wasm-bindgen \
  --target web \
  --no-typescript \
  --out-dir site/wasm \
  --out-name neon_order \
  target/wasm32-unknown-unknown/release/neon_order.wasm

if command -v wasm-opt >/dev/null 2>&1; then
  echo "==> [3/3] Optimizing WASM binary with wasm-opt -O3..."
  wasm-opt -O3 site/wasm/neon_order_bg.wasm -o site/wasm/neon_order_bg.wasm
else
  echo "==> [3/3] wasm-opt not installed (skipping optional binaryen pass)"
fi

ls -lh site/wasm/
gzip -c site/wasm/neon_order_bg.wasm | wc -c | awk '{ printf "Gzipped WASM transfer size: %.1f KB\n", $1 / 1024 }'
