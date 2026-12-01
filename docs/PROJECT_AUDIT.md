# AiMitra Project Audit

Audit date: 2026-11-30. Version audited: 0.2.0 (`main` at `8151e9a`).

**How to read this.** "Verified" means covered by an automated test that ran in CI (Rust tests, TypeScript
tests, builds on Linux and Windows) or confirmed by reading the code. **CI does not start the real app, a
real llama-server or a real model**, and no Windows PC was available during the audit. Anything that needs
those is marked *unverified on hardware*.

Priorities: **P0** critical security/data-loss/app-breaking, **P1** essential function or reliability,
**P2** important improvement, **P3** optional.

## 1. Existing functionality

| Area | State |
|---|---|
| Model registry (3 models) and downloads | Atomic `.part` download, HTTP status, size and GGUF-magic checks, cancellation. Unit/integration tested. SHA-256 verification exists but **no hashes are filled in**. |
| Engine install (Windows) | Downloads llama.cpp's CPU zip, validates, unpacks via PowerShell. Asset selection tested; the download itself *unverified on hardware*. |
| Model load/unload | Serialised loads, auto threads, low-RAM context cap, idle/minimize unload that never runs mid-reply, `model:unloaded` event. Logic tested; real process behaviour *unverified on hardware*. |
| Chat | Streaming via `/v1/chat/completions`, Stop, regenerate, history (search, rename, export), file attach, copy code / copy reply. SSE parsing, Stop and history trimming tested in Rust; UI helpers tested in TS. UI *unverified by eye*. |
| Code execution | Python/JS in-app Run (timeout, kill on drop), terminal window, optional auto-run, multi-file projects (Save / VS Code / Run), live preview in a sandboxed iframe. Path safety and run plans tested. |
| Local API | `/health`, `/v1/models`, `/v1/completions` (proxy to llama-server), loopback only. |
| CI | Frontend build + tests, Rust fmt/clippy/build/tests, Tauri builds (Linux, Windows). Release workflow builds the Windows installer. |

## 2. Broken functionality
None known to be broken by automated checks. Unknown until run on real hardware (see section 9).

## 3. Incomplete functionality
- ~~P1 Model SHA-256 values are empty~~ Partly fixed: the registry values are still empty (cannot be fetched from this environment), but the download now verifies the SHA-256 that Hugging Face publishes in `x-linked-etag`, best effort.
- ~~P1 No download resume or retry~~ Fixed: range-request resume and 3 automatic attempts (tested with a flaky test server). *Unverified against the real Hugging Face CDN.*
- P2 `/v1/completions` is not streaming-tested and has no request validation limits; there is no `/v1/chat/completions` on the local API.
- P2 Java projects only run single files; no dev-server (`npm run dev`) management.
- P2 Markdown is not rendered (text plus code blocks only); no syntax highlighting.
- P3 `ENHANCEMENT_PLAN.md`, `eval/`, `skills/`, `plugins/` are placeholders from earlier work.

## 4. Missing functionality (from the 1.0 directive)
Project Intelligence Engine: **first version added** (folder scan, exclusions, symbols, BM25 search, incremental refresh; no embeddings/Tree-sitter yet). Still missing: file explorer/editor, Git integration, Agent Mode,
code review/test generation, model benchmarks, PDF/image/voice input, VS Code extension, model licence display,
macOS/Linux installers, website. None started.

## 5. Security findings
| ID | Pri | Finding | Status |
|---|---|---|---|
| S1 | P1 | Local API sent `Access-Control-Allow-Origin: *` and had no host check: any web page open in the user's browser could call the model, and DNS rebinding could reach it. | **Fixed** in this branch: requests with an `Origin` header or a non-loopback `Host` are refused; wildcard CORS removed. Tested. |
| S2 | P1 | llama-server was not stopped when AiMitra quit (kept running, holding RAM). | **Fixed**: stopped on app exit, `kill_on_drop` set. *Exit path unverified on hardware.* |
| S3 | P1 | No Content-Security-Policy in `tauri.conf.json`. A strict CSP would also block the inline scripts of the live preview (it inherits the parent CSP), so it needs a design change (serve the preview from a separate origin) and manual testing. | Open |
| S4 | P1 | AI-generated code runs with the user's full permissions (Run, Terminal, auto-run, Run project). It is confirmation-gated and times out, but **it is not sandboxed**; the docs must never call it sandboxed. | Mitigated, not fixed: secrets are stripped from child environments, risky-looking code gets a specific warning every time, nothing is called "sandboxed". Real isolation needs a Windows Job Object/AppContainer (new dependency + Windows testing). See `docs/SECURITY_MODEL.md`. |
| S5 | P2 | Tauri plugins `shell`, `fs`, `process`, `os`, `opener`, `notification`, `clipboard-manager` are registered but the capability file grants only `core:default` and `dialog:default`, so the frontend cannot call them. They are dead weight and should be removed to shrink attack surface (needs Cargo.lock regeneration). | Open |
| S6 | P2 | Run-project writes `.aimitra-run.bat` into the project folder and runs fixed commands by extension; compilers are resolved from PATH (a hostile PATH entry would run). Acceptable for a local desktop tool, document it. | Open |
| S7 | P2 | The engine download trusts GitHub's release asset without a checksum (host is pinned to `github.com/ggml-org/llama.cpp`). | Open |
| S8 | P2 | No `cargo audit` / `npm audit` in CI. Dependabot is enabled. | Open |

Paths from the model are validated (no `..`, absolute paths or drive letters) and projects can only be opened
from `Documents/AiMitra Projects`. Tested.

## 6. Architectural problems
- P2 `src-tauri/src/main.rs` is about 3,900 lines (commands, downloads, process management, API server,
  code runner, projects, tests). It should be split into modules (`models`, `engine`, `chat`, `runner`,
  `projects`, `api`, `state`) in small, tested steps. The unused `src-tauri/src/protocol/` folder is dead code.
- P2 Settings are one JSON file with no schema version or migrations.
- P3 Frontend state is spread between `App.tsx` and components; a model store would simplify it.

## 7. Performance problems
No measurements exist yet. Tokens/second is reported per reply by llama-server. A benchmark on 4/8/16 GB
machines is required before any performance claim (P1 for the low-end promise). The 3 starter models are
1B-4B class; 4 GB machines may not run Phi-3 Mini.

## 8. UI/UX problems
- P1 Never viewed in a real window by the maintainers of this audit; dark mode is not audited screen by screen.
- P2 No Markdown rendering, no syntax highlighting, no toast system (several errors use `window.alert`).
- P2 No keyboard shortcuts; limited accessibility testing.
- P3 No welcome/onboarding flow beyond banners.

## 9. Testing gaps
- No end-to-end test with a real llama-server (needs a model file; CI has no network for models).
- No component/UI tests (only pure-function tests).
- No Windows runtime test of: installer, engine download/unpack, terminal windows, auto-activation, minimize unload.
- No clean-machine install/upgrade/uninstall test.

## 10. Deployment and distribution limits
Windows installer (`.exe`, `.msi`) is built by CI and published on GitHub Releases, **not code-signed**
(SmartScreen warns). No Linux/macOS packages, no WinGet/Chocolatey/Scoop manifests, no website, no checksums
file attached to releases. Signing needs a paid certificate; macOS needs an Apple Developer account.

## 11. Recommended implementation order
1. (done in this branch) S1, S2.
2. Fill real SHA-256 values for the 3 models (needs the files or Hugging Face hash pages; do not guess).
3. Download resume and retry (P1).
4. Manual Windows test pass, fix what breaks (needs the maintainer's PC).
5. Module split of `main.rs` (incremental).
6. Project Intelligence Engine, minimal keyword index first (no new heavy dependencies).
7. Markdown rendering and syntax highlighting.
8. CSP redesign with preview isolation.
9. Agent Mode with approvals and history.
10. Distribution (checksums, WinGet manifest, website) after the above are verified.
