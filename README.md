<div align="center">

# AiMitra

**A private AI coding assistant that runs on your own computer — CPU only, no GPU, no account, no cloud.**

[![CI](https://github.com/manishn1877/AiMitra/actions/workflows/ci.yml/badge.svg)](https://github.com/manishn1877/AiMitra/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)
[![Platform](https://img.shields.io/badge/platform-Windows-0078D6.svg)](https://github.com/manishn1877/AiMitra/releases)

[Web app](https://aimitra-web.manishn1877.workers.dev) · [Download](https://github.com/manishn1877/AiMitra/releases/latest) · [Quick start](#quick-start) · [Contributing](CONTRIBUTING.md) · [Changelog](CHANGELOG.md)

</div>

AiMitra is a desktop chat app for coding help, in the spirit of Cursor or ChatGPT, but everything runs on
your own machine. It is built for small laptops: 4–8 GB of RAM, no graphics card, limited disk space.
Your code and questions never leave your computer.

## Web version

A lighter, chat-only version for the browser lives in [`web/`](web/README.md). It runs on Cloudflare Workers
with Supabase for sign-in and saved chats. Unlike the desktop app, it **does need an account**, and messages
are processed in the cloud by Cloudflare Workers AI.

- Sign in with email, or with Google or GitHub once they are switched on ([setup](web/README.md#google-and-github-sign-in))
- Each account has 50 messages in total
- Saved chats, custom instructions, model comparison, dark and light themes, chat export
- Deploys automatically from `main` with the [Deploy web](.github/workflows/deploy-web.yml) workflow

**Open it: <https://aimitra-web.manishn1877.workers.dev>**

## Why AiMitra

- **Private by design.** Prompts and code stay on your PC. The only downloads are the models and the engine, when you ask for them.
- **Made for small computers.** Small quantized coding models, automatic CPU thread settings, a smaller memory window in low-RAM mode, and automatic unloading when you are idle or minimize the window.
- **Zero setup for the engine.** On first use AiMitra downloads the official CPU build of [llama.cpp](https://github.com/ggml-org/llama.cpp) for you.
- **Feels like a chat app.** Live streaming replies, a Stop button, regenerate, saved chat history with search, rename and Markdown export.
- **Made for coding.** Every code block has **Copy**, **Open in VS Code** and **Run** (Python and JavaScript; off until you allow it in Settings, because there is no sandbox). Attach source files to a question.
- **Understands your project.** Choose a folder and ask "where is login implemented?" or "explain the architecture"; answers use your real files and line numbers (local keyword index, no cloud).
- **Projects, not just snippets.** Replies with several files get Save / Open in VS Code / Run buttons, and web pages show up in a live preview panel while they are written.
- **Switch models in the chat.** Pick any downloaded model from the list under the message box. A model you download is activated automatically.
- **A workspace for your projects.** File explorer and editor, Git status/diff/commit, snapshots you can restore, and a dev server (`npm run dev`) with a live link, all inside the app.
- **An agent that asks first.** Give it a goal; it reads files and proposes changes, and **every change waits for your approval** with a diff. It cannot run commands.
- **Any model, one app (0.4).** Use the on-device engine, Ollama, LM Studio, OpenAI-compatible servers, Anthropic or Gemini; compare them side by side. Keys are kept in the OS keychain.
- **Your documents and memory (0.4).** Ask questions across PDF/Word/text/code files with citations; a memory you approve and can inspect.
- **Agents and tools (0.4).** Research, coding, file, document, planning and data agents, plus an MCP client with per-tool approval. See [docs/NEXT_GEN_ARCHITECTURE.md](docs/NEXT_GEN_ARCHITECTURE.md).
- **Skills and folders (0.4).** Reusable `SKILL.md` skills (`/name request`), PowerPoint/Excel/HTML ingestion, folder indexing with re-scan and retrieval settings.
- **Safer agents (0.4).** File writes and web fetches need a single-use approval that the Rust side verifies; writes are read back to confirm.
- **Open API.** A local server on `127.0.0.1` for tools that speak the OpenAI completions format.

## Quick start

### Use the installer (Windows 10/11)

1. Download the latest installer from [**Releases**](https://github.com/manishn1877/AiMitra/releases/latest) and run it.
2. Open AiMitra → **Models** → download a model (start with *Qwen2.5 Coder 1.5B*).
3. When the download finishes the model activates itself. On the first activation AiMitra also downloads the llama.cpp engine.
4. Ask a coding question in **Chat**.

> Windows may show a SmartScreen warning because the installer is not code-signed yet. Choose **More info → Run anyway** if you trust the download.

### Update from GitHub

Clone once, then run `.\scripts\update.ps1` (Windows) or `./scripts/update.sh` (Linux/macOS) to pull, test and rebuild. Your chats and keys are not in the folder. See [docs/UPDATING.md](docs/UPDATING.md).

### Models

| Model | Download | RAM needed | Good for |
|---|---|---|---|
| Qwen2.5 Coder 1.5B | 1.1 GB | about 3 GB | Everyday coding, fast replies |
| DeepSeek Coder 1.3B | 0.9 GB | about 2.5 GB | Very small machines, code completion |
| Phi-3 Mini 4K | 2.4 GB | about 4 GB | Explanations and general chat |

All models are `Q4_K_M`-class quantizations in GGUF format, downloaded from public Hugging Face repositories, and checked (file header, size, optional SHA-256) before they are used. The app marks models that may not fit in your RAM.

### Run from source

You need [Node.js 22](https://nodejs.org), [Rust](https://rustup.rs) and the
[Tauri prerequisites](https://v2.tauri.app/start/prerequisites/) for your system.

```bash
git clone https://github.com/manishn1877/AiMitra.git
cd AiMitra
npm install
npm run tauri:dev      # development
npm run tauri:build    # installer in src-tauri/target/release/bundle/
```

On Windows the engine installs itself. On macOS and Linux install `llama-server` (part of llama.cpp) with your package manager and make sure it is on your `PATH`.

## How it works

```
React + TypeScript UI  ⇄  Tauri (Rust)  ⇄  llama-server (llama.cpp, CPU)  ⇄  GGUF model
```

- **Frontend:** React, TypeScript, Vite, Tailwind CSS, zustand (chat history is saved in the app).
- **Backend:** Rust with Tauri v2. It downloads and validates models, starts and stops `llama-server`, and streams replies to the UI.
- **Engine:** `llama-server` from llama.cpp, started on port `settings.port + 1`.

## Local API

While AiMitra is running, a local server (default `http://127.0.0.1:11434`) offers:

```bash
curl http://127.0.0.1:11434/health
curl http://127.0.0.1:11434/v1/models
curl http://127.0.0.1:11434/v1/completions \
  -H "Content-Type: application/json" \
  -d '{"prompt": "Write a Python hello world", "max_tokens": 100}'
```

It only listens on your own computer.

## Settings

Settings are stored per user: `%APPDATA%\aimitra\` on Windows, `~/Library/Application Support/aimitra/` on macOS, `~/.config/aimitra/` on Linux. Options include temperature, context length, CPU threads, low-RAM mode, idle auto-unload, theme (light, dark, system) and the API port.

## Roadmap

- [x] Streaming chat with a working Stop button
- [x] Chat history, search, rename and export
- [x] Run and open code from the chat
- [x] Automatic engine install (Windows)
- [x] Multi-file projects and live web preview
- [x] Workspace: editor, Git, snapshots, dev server with a live link
- [x] Agent Mode with approvals
- [ ] In-app terminal
- [ ] Code-signed Windows installer
- [ ] Smaller 0.5B model option
- [ ] macOS and Linux installers
- [x] Project-wide context (local keyword index; semantic/embedding search is planned)
- [ ] VS Code extension for inline completions

More detail: [docs/ROADMAP.md](docs/ROADMAP.md). Guides: [User guide](docs/USER_GUIDE.md) · [Offline install (USB)](docs/OFFLINE_INSTALL.md) · [Models](docs/MODEL_GUIDE.md) · [Troubleshooting](docs/TROUBLESHOOTING.md) · [Architecture](docs/ARCHITECTURE.md) · [Security model](docs/SECURITY_MODEL.md).

Ideas and votes are welcome in [Issues](https://github.com/manishn1877/AiMitra/issues).

## Contributing

Contributions of every size are welcome, from typo fixes to new features. Start with
[CONTRIBUTING.md](CONTRIBUTING.md) and look for issues labelled `good first issue`.
Please read the [Code of Conduct](CODE_OF_CONDUCT.md). Security problems: see [SECURITY.md](SECURITY.md).

New contributors are very welcome, whether you write code, test on an old laptop, improve the docs or just tell us what confused you.

- Browse [good first issues](https://github.com/manishn1877/AiMitra/labels/good%20first%20issue) and [help wanted](https://github.com/manishn1877/AiMitra/labels/help%20wanted).
- Your first pull request takes about ten minutes: see [CONTRIBUTING.md](CONTRIBUTING.md).
- Have a slow computer? Your test results are valuable: fill in the table in [docs/PERFORMANCE.md](docs/PERFORMANCE.md).
- Be kind: we follow the [Code of Conduct](CODE_OF_CONDUCT.md).

## License

[MIT](LICENSE). AiMitra uses [llama.cpp](https://github.com/ggml-org/llama.cpp) (MIT) and downloads models that carry their own licenses; check each model's page before commercial use.
