# Contributing to AiMitra

Thank you for helping! AiMitra is a small project, so every contribution matters, whether it is a typo fix,
a bug report or a new feature.

## Good first steps

- Look for issues labelled **good first issue** or **help wanted**.
- Try the app on your own computer and report anything confusing. Tell us your CPU and RAM.
- Add or improve a test, or fix a typo in the docs.

## Setup

You need [Node.js 22](https://nodejs.org), [Rust](https://rustup.rs) and the
[Tauri prerequisites](https://v2.tauri.app/start/prerequisites/).

```bash
git clone https://github.com/<your-username>/AiMitra.git
cd AiMitra
npm install
npm run tauri:dev
```

## Project layout

```
src/                 React + TypeScript frontend
  components/        ChatPanel, ChatHistory, MessageContent, ModelSelector, SettingsPanel, EngineBanner...
  hooks/             useChat (streaming)
  lib/               chat store, model registry, helpers (with *.test.ts files)
src-tauri/src/main.rs  Rust backend: commands, model downloads, engine install, chat streaming, API server
.github/workflows/   ci.yml (checks) and release.yml (Windows installer)
```

## Before you open a pull request

Run the same checks as CI:

```bash
npm run build && npm test                      # frontend
cd src-tauri
cargo fmt --check
cargo clippy -- -D warnings
cargo test --locked                            # backend
```

Then:

1. Create a branch: `git checkout -b fix/short-description`.
2. Keep the change focused. Add or update tests for behaviour you change.
3. Add a line under **Unreleased** in [CHANGELOG.md](CHANGELOG.md).
4. Use clear commit messages, for example `fix(chat): stop button ignored during loading`.
5. Open the pull request and fill in the template. CI must be green before it is merged.

## Rules we follow

- Never commit secrets, API keys or tokens.
- Do not add model download URLs you have not checked; every registry entry must be a real, public file.
- Do not weaken or disable CI checks to make a pull request pass.
- Keep user data safe: never delete user files or chat history without confirmation.

## Reporting bugs and ideas

Use the issue templates. For a bug include your Windows version, CPU, RAM, the model you used and what you expected to happen.
Security problems go through [SECURITY.md](SECURITY.md), not public issues.

By contributing you agree that your work is released under the [MIT License](LICENSE) and that you will follow the [Code of Conduct](CODE_OF_CONDUCT.md).
