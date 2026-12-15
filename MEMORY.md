# MEMORY.md - AiMitra handoff

Read this first in every session, then verify against the repository (source code wins over this file).

## Project
AiMitra: private, CPU-only, local-first AI coding assistant (Tauri v2 + Rust + React/TypeScript + llama.cpp).
Repo: https://github.com/manishn1877/AiMitra - owner `manishn1877`. User is on Windows 10/11 (Git Bash).
Goal: verified, professional 1.0. Master directive: see the user's attached brief (phases 0-12, release gates).

## Environment limits (important)
- The assistant's sandbox cannot compile Rust or run npm/the app. **CI is the only verification** (about 8 min).
- Use `gh api` REST for PRs/merges (GraphQL and MCP create-PR are blocked). Tag pushes are blocked: release by
  pushing a branch `release/vX.Y.Z` (workflow `release.yml`). Repo description/topics could not be set via API.
- Stop-hook "unpushed commits" messages after squash merges are stale; check `git ls-remote` + `git cherry`.
- `rustc`, `cargo-clippy`, `rustfmt` ARE installed locally: std-only modules can be compiled/tested/clippy'd with `rustc --edition 2021 --test file.rs` and `clippy-driver -D warnings`. Full crate cannot build (no registry).
- Local `tsc` is unreliable (node_modules incomplete); trust CI.
- No accounts/credentials for X, Reddit, dev.to, WinGet, signing certificates. Do not ask for passwords in chat.

## Version / state
- Released: v0.2.0 (GitHub Release with Windows .exe/.msi). `main` has more (see changelog Unreleased).
- Latest `main` commit when this file was written: `8151e9a` (PR #56).
- Latest merged: #59 (`67aadfb`) download resume/retry. Open work branch: `feat/project-intelligence`.

## Done (verified by CI unless noted)
- [x] Download validation, atomic downloads, cancellation (#41)
- [x] Chat history store, code runner, VS Code open (#42)
- [x] Dependabot cleanup, all merged/closed (#38, #43-#49)
- [x] Streaming chat engine, Stop, generation guard, load lock, CPU tuning (#50)
- [x] Model switcher, auto-activate after download, attach files, regenerate, chat search/rename/export (#51)
- [x] Engine auto-install (Windows), LICENSE (MIT), release workflow, docs, v0.2.0 release (#52, #53)
- [x] Copy code / Copy reply (#54); Terminal button + auto open/run (#55); multi-file projects + live preview (#56)
- [x] docs/PROJECT_AUDIT.md; local API hardening S1 + llama-server stop on exit S2 (#58)
- [x] Download resume/retry + origin SHA-256 check (#59)
- [-] Project Intelligence v1 (`src-tauri/src/project_index.rs`, std-only, 9 tests also run locally with `rustc --test`; commands index_project/refresh_project/project_context/clear_project; UI chip + context injection). Branch feat/project-intelligence.

## Not verified on real hardware (needs the maintainer)
Installer on clean Windows, engine download/unpack, model download + auto-activate, streaming UI, Stop,
terminal windows, auto-run, project run, live preview, minimize/idle unload, quit kills llama-server.

## Not started
Project Intelligence v2 (embeddings, Tree-sitter, import graph); file explorer/editor; Git panel; Agent Mode; Markdown rendering; syntax highlighting;
CSP; module split of `main.rs`; model SHA-256 values; download resume/retry; benchmarks; website;
WinGet/Choco/Scoop; Linux/macOS packages; VS Code extension; docs/ARCHITECTURE, INSTALLATION, USER_GUIDE,
MODEL_GUIDE, TROUBLESHOOTING, DEVELOPMENT, ROADMAP, RELEASE_CHECKLIST, DISTRIBUTION, FINAL_PROJECT_REPORT.

## Known limitations
Code execution is NOT sandboxed (runs with user's permissions, confirmation-gated). Installer unsigned.
Only 3 models, no SHA-256 values. Java runs single files only. No dev-server management.

## Tests (actual)
CI on `main` @ 8151e9a: Frontend, Backend (fmt, clippy -D warnings, build, tests), Tauri Linux, Tauri Windows all passed.
Rust tests: about 40 in `main.rs`; TS tests: `src/lib/*.test.ts` (18 passing locally with tsc+node).

## Next tasks (in order)
1. Merge feat/project-intelligence when its 4 checks pass.
2. Optional: pin real SHA-256 values in the registry (needs the actual hashes; do not guess).
4. Split `main.rs` into modules incrementally (start with `runner`, `projects`, `api`).
5. Minimal Project Intelligence (folder scan, exclusions, keyword index, retrieval with file:line evidence).
6. Markdown rendering + syntax highlighting; docs set from the directive.
Recommended command at session start: `git fetch && git log --oneline origin/main -5 && gh api repos/manishn1877/AiMitra/pulls?state=open`.

## Update: markdown & highlighting
- `src/lib/markdown.ts`, `src/lib/highlight.ts` (+ tests) wired into `MessageContent.tsx`. No new deps. Not yet verified visually in the real app.
- Previous open branch `feat/project-intelligence` is merged (#60); ignore stale hook warnings about it.
- Next: split `main.rs` into modules incrementally; then explorer/editor/Git panel.

## Phase 3 (branch phase/3-workspace) - written locally, NOT yet on GitHub
- Rust: `src-tauri/src/workspace.rs` (std-only, 13 tests pass via `rustc --cfg local_check --test`; clippy -D warnings clean) and `workspace_commands.rs` (Tauri commands + dev server). `Cargo.toml` got `[lints.rust] unexpected_cfgs` for the `local_check` cfg.
- Frontend: `WorkspacePanel.tsx`, `lib/workspaceTools.ts` (+tests; 37 frontend tests pass).
- Not built locally (no full crate / no node_modules for tsc): CI is the first real compile. Not run on real Windows.
- Not done in phase 3: embedded interactive terminal (external terminal windows remain), syntax-highlighted editor, multi-tab editing.

## Phase 4 (branch phase/4-agent, stacked on phase/3-workspace)
- `src/lib/agent.ts` (parser, limits, prompt; 8 tests), `agentStore.ts` (persisted history), `components/AgentPanel.tsx`, Rust `ws_preview_write`.
- Each step is a single stateless prompt (instructions + goal + history) so small context windows and history trimming cannot drop the rules.
- Deliberately NO shell/network tool. Writes always need approval (no auto-approve option).
- Phase 3 CI first run failed only on 2 clippy lints (fixed); everything else compiled.

## Phase 5 (branch phase/5-security, stacked on phase/4-agent)
- `exec_policy.rs` (3 tests; std-only) + `scrub_env()` applied at run_code, terminal, run_project, dev server and npm install. `riskScan.ts` (5 tests) wired into CodeBlock confirmations. `docs/SECURITY_MODEL.md`.
- Phase 3 PR #62 merged after green CI (first run failed on 2 clippy lints, fixed).
- Deliberately NOT done: Job Object/AppContainer isolation (needs dep + Windows test), CSP (could blank app untested), plugin removal (needs Cargo.lock regen).

## Phase 6 (branch phase/6-advanced, stacked on phase/5-security)
- `slashCommands.ts`, `contextMeter.ts` (+tests), wired into ChatPanel (suggestions list, meter using `get_settings().contextLength`). Token count is a chars/4 estimate and is labelled approximate.
- Not done from "advanced features": model benchmarks UI, prompt library editing, import/export of settings.

## Phase 7 (branch phase/7-ui, stacked on phase/6-advanced)
- `shortcuts.ts` (+tests), `ShortcutsHelp.tsx`, App key handler, focus/reduced-motion CSS, version from package.json.
- NOT done: full visual redesign, dark-mode audit with screenshots (no way to run the app here), responsive pass for narrow windows. Needs a human look on Windows.

## Phases 8-9 (branches phase/8-modularise, phase/9-ci)
- main.rs 4300 -> ~2300 lines; modules `chat engine power project_commands projects runner` use `use super::*;`, items are `pub`, commands are referenced as `module::name` in generate_handler. NOT compiled locally (no crates): CI is the check. If CI fails on phase 8, look for visibility / glob-import problems first.
- Phase 9: `commandContract.test.ts`, `security-audit.yml` (weekly, non-blocking). CI already ran fmt, clippy -D warnings, build, tests, Tauri builds.
- Remaining main.rs: types/state, model registry, settings/download commands, API server, tests.

## Status after phases 3-12 (1 Dec 2026)
- PRs #62-#70 merged to main (phase PRs with merge commits). All CI green before merge. Local branches phase/* are merged and can be deleted.
- Written, untested on real Windows: everything in docs/FINAL_PROJECT_REPORT.md "NOT run on real hardware".
- Next: build a pre-release, human test pass (docs/RELEASE_CHECKLIST.md), then v0.3.0; then signing/packaging submissions (docs/DISTRIBUTION.md).

## Offline install (15 Dec 2026)
- Branch `feat/offline-install`: `offline.rs` (`import_model_file`, `install_engine_from_file`), `offline_files.rs` (std-only, unit-tested), UI in ModelSelector/EngineBanner/App, `docs/OFFLINE_INSTALL.md`, untested `scripts/make-offline-pack.ps1`.
- `offline.rs` is only verified by CI compile; nothing tried on real Windows hardware.

## Lotus, feedback, voice (15 Dec 2026)
- Branch `feat/lotus-feedback-voice`: `LotusLoader.tsx` (+ElapsedTimer), `ReplyFeedback.tsx` (issue draft via opener plugin; capability `opener:default` added), `useVoice.ts`, libs `elapsed/feedback/feedbackStore/voice` with tests (71 pass).
- Voice dictation relies on WebView2 SpeechRecognition (may be unavailable/online-only). Real offline speech-to-text (whisper.cpp) is future work.
- Release `v0.3.0-beta.2` push was blocked by a safety check; do only if the user asks by name.
