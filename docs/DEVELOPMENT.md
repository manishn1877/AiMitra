# Development

## Setup
Node.js 22, Rust (stable), and the [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/). On Windows also the MSVC build tools and WebView2.

```bash
git clone https://github.com/manishn1877/AiMitra.git && cd AiMitra
npm install
npm run tauri:dev        # run the app with hot reload
npm test                 # frontend/unit tests (tsx --test)
npm run build            # type-check + production frontend build
cd src-tauri && cargo fmt --all -- --check && cargo clippy --all-targets -- -D warnings && cargo test
```

## Layout
See [ARCHITECTURE.md](ARCHITECTURE.md). Backend commands are registered in `generate_handler!` in `main.rs`; `src/lib/commandContract.test.ts` fails if the UI calls a command that is not registered.

## Conventions
- Put logic in pure, tested functions (`src/lib`, `workspace.rs`) and keep components thin.
- Anything that touches the file system takes a project root plus a relative path and validates it (`workspace.rs`).
- Never run a command assembled from model text. Commands come from fixed tables.
- Never log or commit secrets. Child programs get a scrubbed environment (`exec_policy.rs`).
- Write the CHANGELOG entry under *Unreleased* with the change.
- CI must be green (fmt, clippy `-D warnings`, build, tests, Tauri builds). Do not disable checks.

## Std-only module checks (no Tauri needed)
```bash
cd src-tauri/src
rustc --edition 2021 --cfg local_check --test workspace.rs -o /tmp/ws && /tmp/ws
rustc --edition 2021 --test exec_policy.rs -o /tmp/ep && /tmp/ep
rustc --edition 2021 --test project_index.rs -o /tmp/pi && /tmp/pi
```

## Releasing
See [RELEASE_CHECKLIST.md](RELEASE_CHECKLIST.md).
