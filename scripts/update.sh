#!/usr/bin/env bash
# Updates your AiMitra folder from GitHub and rebuilds it.
#   ./scripts/update.sh             pull, install, check, build packages
#   ./scripts/update.sh --no-build  pull and install only (then: npm run tauri:dev)
# Chats, documents and keys live in the app's data folder, not here, so updating never touches them.
set -euo pipefail
cd "$(dirname "$0")/.."
BRANCH="${AIMITRA_BRANCH:-main}"

[[ -d .git ]] || { echo "Not a git clone. Run: git clone https://github.com/manishn1877/AiMitra.git"; exit 1; }
if [[ -n "$(git status --porcelain)" ]]; then
  echo "Local changes found; saving them in a stash so nothing is lost."
  git stash push -u -m "before-update $(date -Iseconds)"
fi
git fetch origin
git checkout "$BRANCH"
git pull --ff-only origin "$BRANCH"
npm ci
echo "==> Checks"
npm test
if [[ "${1:-}" == "--no-build" ]]; then echo "Updated. Start it with: npm run tauri:dev"; exit 0; fi
echo "==> Building (first build takes a while)"
npm run tauri:build
echo "Done. Packages: src-tauri/target/release/bundle/"
