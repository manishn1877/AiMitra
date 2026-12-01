# Release checklist

Mark an item only when it was actually done and checked.

## Before tagging
- [ ] `main` is green: Frontend, Backend (fmt, clippy, build, tests), Tauri Linux, Tauri Windows.
- [ ] `CHANGELOG.md`: *Unreleased* moved under the new version with today's date.
- [ ] Version bumped in `package.json`, `src-tauri/Cargo.toml` (and `Cargo.lock`), `src-tauri/tauri.conf.json`.
- [ ] README roadmap and model table match the code.
- [ ] Security audit workflow has no unresolved high/critical findings, or each is documented.

## Manual test on a clean Windows 10/11 machine (cannot be automated here)
- [ ] Install from the built `.exe`; SmartScreen behaviour noted.
- [ ] First run: engine installs, a model downloads, activates, and answers.
- [ ] Stop button works mid-reply; closing the app ends `llama-server` (check Task Manager).
- [ ] Copy code / VS Code / Terminal / Run on a Python and a JavaScript example.
- [ ] Project save, preview, Run project.
- [ ] Workspace: edit + save, snapshot + restore, Git init + commit, dev server start/stop.
- [ ] Agent: one approved change, one rejected change, Stop.
- [ ] A 4 GB and an 8 GB machine: note speed (tokens/second shown in the status bar) in `docs/PERFORMANCE.md`.

## Publish
- [ ] `git tag vX.Y.Z && git push origin vX.Y.Z` (starts the Release workflow).
- [ ] Release page has `.exe`, `.msi`, release notes, and SHA-256 checksums.
- [ ] Download the published installer and compare its SHA-256 with the notes.
