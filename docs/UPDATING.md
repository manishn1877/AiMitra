# Updating AiMitra from GitHub

Your chats, documents, memory and settings live in the app's data folder and your API keys in the OS keychain.
Neither is inside the project folder, so pulling a new version never deletes them.

## First time
```
git clone https://github.com/manishn1877/AiMitra.git
cd AiMitra
```

## Every update
* **Windows (PowerShell):** `.\scripts\update.ps1`
* **Linux / macOS:** `./scripts/update.sh`

The script stashes any local edits, fast-forwards `main`, installs dependencies, runs the tests and builds the
installer. Add `-NoBuild` (PowerShell) or `--no-build` (shell) to skip the build and use `npm run tauri:dev`.
Requirements: Git, Node.js 22, Rust and the [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/).

If you only want the ready-made installer, download it from
[Releases](https://github.com/manishn1877/AiMitra/releases) instead.
