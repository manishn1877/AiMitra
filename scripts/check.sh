#!/usr/bin/env bash
# Runs the same checks as CI so you can find problems before opening a pull request.
#   ./scripts/check.sh          everything
#   ./scripts/check.sh --fast   frontend only (no Rust toolchain needed)
set -euo pipefail
cd "$(dirname "$0")/.."

echo "==> Frontend tests"
npm test

echo "==> Frontend type-check and build"
npm run build

if [[ "${1:-}" == "--fast" ]]; then
  echo "Skipped Rust checks (--fast)."
  exit 0
fi

cd src-tauri
echo "==> Rust formatting"
cargo fmt --all -- --check
echo "==> Rust lints"
cargo clippy --all-targets -- -D warnings
echo "==> Rust tests"
cargo test --locked

echo "All checks passed."
