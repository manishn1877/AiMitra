# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.5.0-beta.1] - 2026-12-26

Beta. The installers are unsigned and have not been tried on a clean Windows machine.

### Added
- Five starter skills: **Library → Personalise → Add starter skills**.

### Web version
- Five starter skills in both apps; the web app now formats code with a Copy button and can search chats.
- Web: Google and GitHub sign-in (when enabled), and a limit of 50 messages per account in place of 50 a day.
- New chat-only web app in `web/`. The GitHub Pages workflow is replaced by a Cloudflare deploy, which also serves the old landing page at `/about`.

### Changed
- Five-item sidebar with page tabs; slide-over menu on narrow windows.
- Dark theme is the default for new installs. Animated lotus while starting; lotus logo in the sidebar.
- The model picker is in the message box.
- One broken page no longer blanks the whole window.

### Security
- **Behaviour change:** running code (Run, Terminal, project scripts, npm dev servers) is off until you allow it in Settings.
- Adding or changing an MCP server command, or letting a tool run without asking, needs a native confirmation.
- Upgraded `zip`, `quick-xml`, `pdf-extract` and `rustix` to clear 9 `cargo audit` vulnerabilities.
- The llama.cpp engine download must match GitHub's published SHA-256.
- Opening a project web page no longer goes through `cmd`; `llama-server` is no longer picked up from a folder relative to where AiMitra was started.
- Git status no longer runs a repository's `core.fsmonitor` program.

### Fixed
- A very long dev-server log line with non-English text could crash the log reader.
- Timeouts and Stop left child processes running (all of them on Linux and macOS for dev servers).
- Endless program output could use up memory.
- Settings are written atomically; a damaged settings file is copied to `settings.json.corrupt`; settings from older versions keep their values.

## [0.4.0-beta.1] - 2026-12-22

### Also in this beta
- Security: SQLite updated (RUSTSEC-2026-0459).
- Editor line numbers, PHP/Ruby/Swift/Kotlin highlighting, more code risk rules, `/optimize` and `/commit`, Ctrl+L.
- `scripts/update.ps1` and `scripts/update.sh`; download site in `site/`.

### Reference-pack upgrade
- Rust-enforced single-use approval tickets for web fetch and file writes; verified writes; agent run budgets.
- PPTX, XLSX and HTML documents; folder indexing and re-scan; retrieval settings.
- `SKILL.md` skills (slash command and agent tool).
- Provider retry on 429/502/503/504 and time-to-first-token display.
- Restored context meter, auto-run code and voice toggles. See `docs/UPGRADE_FROM_JAN_LOBEHUB.md`.

AiMitra becomes a multi-provider AI workspace. This release is built and unit-tested, but has **not** been run on real Windows hardware, against real cloud accounts, or with a real OS keychain; see "Known limits" in `docs/NEXT_GEN_ARCHITECTURE.md`.

### Added
- **Any model, one chat.** Connect Ollama, LM Studio, OpenAI-compatible servers (OpenAI, OpenRouter, vLLM…), Anthropic and Google Gemini next to the built-in on-device engine. Model discovery, connection test, streaming and Stop for every provider. API keys live in the operating-system keychain (owner-only file fallback), never in the database or logs.
- **Compare models**: one prompt to 2-4 models side by side, with timing. Nothing is saved.
- **Conversations are a tree.** Edit-and-resend and Regenerate keep the old version as a sibling you can flip back to (1/2, 2/2); branch any reply into a new chat; folders, pin, archive, full-text search (`folder:`, `pinned:`, `archived:`); export as Markdown or JSON; import JSON. Chats moved from localStorage to a SQLite database; old chats are imported once and the old data is kept as a backup key.
- **Knowledge**: add PDF, DOCX, TXT, Markdown, CSV, JSON and code files. Answers cite passages as [1], [2] with a sources strip. Hybrid keyword + semantic search; semantic search only runs when you pick an embedding model, otherwise it is keyword-only and says so.
- **Memory** you control: nothing is saved without approval; suggestions wait in a banner and in Memory; edit, pin, disable, export, import, delete all. Preferences always apply, other memories are retrieved by relevance.
- **Agents**: Research, Coding, File analysis, Documents, Planning, Data analysis and External tools, each with its own tool allow-list. File changes show a diff; web fetches and tool calls need approval; web fetches are SSRF-guarded; tool output is treated as data.
- **MCP client** (stdio and Streamable HTTP): config in the standard `mcpServers` JSON, tool discovery, per-tool Ask / Always / Never policy, enable switches, server status, stderr tail and an activity log with secrets masked.
- **Personas**, parameters (temperature, max tokens), custom instructions, command palette (Ctrl+K), Ctrl+1-9 page shortcuts, conversation compaction (non-destructive summary).
- New pure-Rust crate `aimitra-core` (providers, RAG, memory, MCP, store, SSRF guard) with its own tests.

### Changed
- New navigation and visual refresh (bundled Inter and JetBrains Mono fonts; light and dark themes).
- The Google Fonts request was removed: AiMitra no longer contacts any font server.

### Known behaviour changes
- Auto-open-in-editor / auto-run-code after a reply were part of the old chat panel and are not wired into the new chat view yet (Code blocks still have Run / VS Code buttons).

## [Unreleased]

### Added
- **Voice typing fixes**: the microphone button is always visible, with a clear message and a Win + H tip when the web view has no speech recognition; choose the dictation language (Hindi, Tamil, Telugu, Bengali, Marathi, English variants and more). The message box grows with its text and a button jumps to the latest message; the chat no longer yanks you to the bottom while you read older text.
- **Custom instructions** (tone, language, coding style) that are added to every chat, and an **Edit** button on your own messages to change and resend them.
- **Lotus loader and timer**: the AiMitra lotus opens and closes while the model loads or thinks, with a running timer (stops moving when the system asks for reduced motion).
- **Thumbs up / down on every reply.** Thumbs down offers a pre-filled GitHub issue draft; nothing is sent until the person submits it, and chat text is included only if they tick the boxes. The welcome screen shows rating counts (stored on this computer only) and a "Share an idea or problem" button.
- **Voice**: a microphone button for dictation, optional auto-send, a read-aloud button per reply and an optional "read replies aloud" mode. Dictation uses the system speech service of the web view and may need internet; reading aloud uses installed system voices. Feature-detected: hidden when unavailable. Not yet tried on real Windows hardware.

### Added
- **Offline install**: import the engine (zip, folder or `llama-server.exe`) and a `.gguf` model from a file, folder or USB stick, with name, size, GGUF-header and SHA-256 checks. See `docs/OFFLINE_INSTALL.md`. Verified by unit tests of the file helpers only; not yet tried on real hardware.

### Contributor experience
- `scripts/check.sh` / `scripts/check.ps1` run the same checks as CI (with a `--fast` frontend-only mode), a Codespaces/devcontainer setup, an updated CONTRIBUTING guide with a ten-minute first pull request, and issue-template links to the troubleshooting guide and security policy.

### Changed
- Errors now show a short, friendly explanation and a next step (for example "The computer ran out of memory: close other programs or pick a smaller model"), with the technical details one click away.
- The empty chat screen suggests different starter prompts each day and shows a small tip.

## [0.3.0] - 2026-12-01

First beta of 0.3.0 (Workspace, Agent Mode, security hardening, Markdown). Not yet tested on real hardware: please report problems.

### Internal
- `main.rs` split into `chat`, `engine`, `runner`, `projects`, `project_commands` and `power` modules (a pure move; behaviour unchanged).
- New test that fails if the UI calls a backend command that is not registered.
- Weekly `Security audit` workflow (`npm audit`, `cargo audit`) that does not block pull requests.

### Changed (UI/UX)
- Keyboard shortcuts: Ctrl/Cmd + 1-5 switch pages, Ctrl+N new chat, Ctrl+B sidebar, Ctrl+/ opens a shortcuts list.
- Visible focus outlines for keyboard users, `aria-current` on the active page, and animations are turned off when the operating system asks to reduce motion.
- The sidebar shows the real app version instead of a hard-coded one.

### Added (chat helpers)
- **Slash commands** in the message box: `/explain`, `/fix`, `/tests`, `/refactor`, `/docs`, `/review`, `/convert <language>`, `/project <idea>`. They expand into complete prompts that work well with small models; typing `/` shows the list.
- **Chat size meter**: once a chat passes half of the model's context window it shows an approximate token count and warns before old messages start being left out.

### Security
- Secret-looking environment variables (API keys, tokens, passwords, cloud credentials) are no longer passed to generated code, terminals, `npm` or dev servers.
- Run / Terminal now warn specifically when code looks risky (deleting files, registry, shutdown, download-and-run, encoded commands, other programs, network, infinite loops) and ask every time for high-risk code. The scan is a heuristic, not protection.
- New `docs/SECURITY_MODEL.md` states what is and is not protected. Execution remains unsandboxed and is described that way.

### Added (Agent Mode)
- **Agent tab**: give the local model a goal for one project. It works in a bounded loop (max 10 steps, 8 file changes) using only `list_dir`, `read_file`, `write_file` and `finish`. It cannot run commands or leave the project folder. Every write shows a diff and waits for your approval; a snapshot is taken before edits. Stop works at any time; stuck loops and badly formatted replies end the run. Past runs are kept in a history list.

### Added (Workspace)
- **Workspace tab**: browse, create, rename and edit files of projects saved by AiMitra, with Ctrl+S and an unsaved-changes marker. "Delete" moves files to `.aimitra/trash` instead of erasing them.
- **Git panel**: status, per-file diff against the last commit, commit (local only, AiMitra never pushes) and "Start version control" for plain folders.
- **Snapshots**: manual snapshots plus an automatic one before edits (max one per 2 minutes, newest 20 auto snapshots kept). Compare with the current state, diff any file, and restore (a safety snapshot is taken first).
- **Dev server**: start/stop `npm run dev` / `npm start` (the script body comes from your package.json, as with any npm project) or a static Python server for `index.html`; logs stream in the panel and the first `localhost` URL becomes a link. Optional `npm install` first. Stopped when AiMitra quits.
- Path safety: all workspace paths are validated (no `..`, absolute paths, symlink escapes, or `.git` / `.aimitra`).

### Added
- Markdown rendering in chat replies (headings, bold/italic, inline code, lists, quotes, rules). Built in-house; output is rendered as React elements, never raw HTML, and only http(s) links are recognised (shown with the address visible).
- Syntax highlighting in code blocks (JS/TS, Python, Java/C#/Kotlin, C/C++, Rust, Go, shell, SQL) with no new dependencies.

### Added
- **Ask about a project.** Pick a folder under the message box ("Ask about a project") and questions are answered from its files. AiMitra scans the folder (skipping `node_modules`, build output, `.git`, secrets such as `.env` and key files, binary and very large files, and never following symbolic links), keeps a local search index (BM25 over overlapping code chunks, with identifier-aware matching and file-name/symbol bonuses) and adds the most relevant code, with real line numbers, to your question. Replies list the files that were searched. Changed files are picked up automatically before each question. Nothing leaves your computer. For small models only about 3,000 characters of project code are added per question.


### Changed
- **Downloads resume and retry.** An interrupted model download keeps its partial file and continues from where it stopped (HTTP range requests), with up to 3 automatic attempts; pressing download again also resumes. Errors that cannot be fixed by retrying (login pages, wrong file, bad checksum) still delete the partial file.
- **Checksum from the origin.** When the registry has no SHA-256 for a model, the SHA-256 that Hugging Face publishes for the file (`x-linked-etag`) is checked after the download.

### Security
- The local API no longer allows access from web pages: wildcard CORS removed, requests with an `Origin` header or a non-loopback `Host` header are refused (protects against drive-by and DNS-rebinding use of your model).
- Quitting AiMitra now stops llama-server instead of leaving it running in the background.

### Added
- `docs/PROJECT_AUDIT.md` and `MEMORY.md` (project handoff).

### Added
- **Multi-file projects.** When a reply contains several files (the file name is read from the code fence, a first-line comment or the line above), a bar appears under it: **Save project** (to Documents/AiMitra Projects), **Open in VS Code** (the whole folder) and **Run** (Python, JavaScript, Java, Go, C, C++, PowerShell in a terminal window; web pages open in your browser).
- **Live preview.** A side panel renders the web page being written (HTML with its CSS and JavaScript) and updates while the reply streams. It runs in a sandboxed frame.
- The assistant is now told to name every file in its code fences.

### Added
- **Terminal button** on Python and JavaScript code blocks: runs the code in its own console window (Windows), so programs that ask for typed input, such as a calculator, work.
- **After each reply** options under the message box: *Open in VS Code* and *Run code*. Both are off by default; turning on *Run code* asks for confirmation. The output is posted into the chat, and programs that need keyboard input open in a terminal window instead.

### Added
- Two clear copy buttons: **Copy code** inside every code block (code only) and **Copy reply** under each message (the whole text: explanation and code). Both show "Copied" or "Copy failed".

## [0.2.0] - 2026-11-29

### Added
- **Streaming chat.** Replies appear word by word using llama-server's chat endpoint, so each model's own chat template is used.
- **Working Stop button.** Stopping really ends generation and keeps the text received so far.
- **Model switcher in the chat**, with RAM-fit hints and a loading indicator. A model activates automatically when its download finishes.
- **Automatic engine install (Windows).** AiMitra downloads the official llama.cpp CPU build from GitHub on first use.
- **Chat history** with search, rename and Markdown export; **regenerate** the last reply; **attach** text or code files to a message.
- **Run and open code:** Copy, Open in VS Code and Run (Python/JavaScript, with confirmation and timeout) on every code block.
- Windows installer built by GitHub Actions on version tags, MIT license, security policy, code of conduct, issue and pull request templates.


### Changed
- CPU and low-RAM tuning: automatic thread count, a smaller context window in low-RAM mode, single processing slot.
- Idle and minimize auto-unload never run while a reply is being generated; the UI now learns when the model is unloaded.
- Only one model load can run at a time.
- README and CONTRIBUTING rewritten to describe what the app really does today.
- Dependencies updated (sysinfo 0.40, axum 0.8, reqwest 0.12 and others).

### Fixed
- Model downloads: replaced dead CodeQwen1.5 / Stable Code URLs (HTTP 401) with verified public repos (Qwen2.5-Coder 1.5B, DeepSeek Coder 1.3B via TheBloke, Phi-3 Mini official q4). Removed third-party proxy mirrors.
- Downloads now write to `<file>.part`, check HTTP status, byte count, GGUF header and optional SHA-256, and only then rename into place. Failed re-downloads no longer delete an installed model. Stalls time out after 60 s; duplicate downloads are rejected.
- The backend now looks up download URLs and filenames from its own registry instead of trusting the webview.
- Added Rust regression tests for the 29-byte "Invalid username or password." case, HTTP 401, checksum mismatch and atomic publish.

## [0.1.0] - 2024-01-15

### Added

- **AiMitra branding** - Renamed from CodeMitra toAiMitra
- **Extended Model Registry** - Added 11 new models for a total of 15+ models
  - CodeQwen 1.5B (recommended)
  - DeepSeek Coder 1.3B (recommended)
  - Phi-3 Mini 4K (recommended)
  - Stable Code 3B
  - CodeLlama 7B Instruct
  - Mistral 7B Instruct v0.2
  - Gemma 2 9B IT
  - Qwen2.5 Coder 7B
  - Open Hermes 2.5 Mistral 7B
  - WizardCoder 1.5B/7B
  - StarCoder2 3B
  - Yi Coder 1.5B
  - Arcore 7B Inst
  - Mini-Starcoder2 1.5B
  - DeepSeek V2 Lite

- **Protocol Conversion Layer** (from deepseek-recipe)
  - OpenAI Chat Completions API support
  - Anthropic Messages API support
  - OpenAI Responses API support
  - Structured output support (JSON schema)
  - Streaming response handlers

- **Enhanced API Server** (port 11434 by default)
  - OpenAI-compatible completions endpoint
  - Models listing endpoint
  - CORS support for local development
  - Health check endpoint

- **Model Management**
  - Download models with mirror support
  - Progress tracking during downloads
  - SHA256 verification
  - Auto-delete loaded models before deletion

- **System Integration**
  - Real-time system stats monitoring
  - RAM usage tracking
  - CPU usage tracking
  - Token generation speed (tok/s)
  - Thermal state detection (Windows/Linux)

- **PonyTail Plugin Support**
  - Enhanced plugin loading
  - Better plugin lifecycle management

- **Developer Tools**
  - Slash commands: /review, /commit, /compact, /cost, /doctor, /tasks
  - Skills system infrastructure
  - IDE bridge foundation
  - Agent tools (FileRead, Write, Edit, Grep, Glob, Bash, WebSearch, WebFetch, Agent)

- **Cross-platform Support**
  - Windows 10/11
  - macOS 12+
  - Linux (Ubuntu, Fedora, Arch)

- **Plugin System**
  - Created `plugins/` directory with README.md
  - PonyTail plugin integration for enhanced extensibility

- **Skills System**
  - Created `skills/` directory with README.md
  - Infrastructure for custom skill definitions

- **Evaluation Framework**
  - Created `eval/` directory with README.md
  - Infrastructure for benchmarking and testing


### Changed

- **Rebranding**: Changed name from CodeMitra toAiMitra
- Updated all file references
- Updated config directory path
- Updated documentation

### Fixed
- Fixed Rust compilation errors with `parking_lot` mutex handling in async contexts
- Fixed `Send` trait violations by properly managing lock lifetimes
- Fixed unused import/variable warnings
- Fixed channel naming inconsistencies

---

## [0.0.1] - Initial Development

### Added

- Initial project setup with Tauri 2
- React 18 frontend with TypeScript
- Tailwind CSS styling
- Basic chat interface
- Model selection UI
- Settings panel
- Status bar with system metrics
- llama.cpp server integration
- Basic model download support
- 4 recommended models

### Security

- Initial release - No known vulnerabilities