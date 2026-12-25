# AiMitra security model

This page says plainly what AiMitra protects and what it does not.

## What stays on your computer
- Models, chats, project files and the project index never leave your machine. AiMitra makes network requests only to download models and the llama.cpp engine (Hugging Face, GitHub) and, if you press "Start server" with "npm install" ticked, to the npm registry through npm.
- The local API server and llama-server listen on `127.0.0.1` only and reject requests from other websites (Origin/Host checks).

## Code that AiMitra runs for you
Run, Terminal, Run project and the Workspace dev server start real programs on your computer.

**This is not sandboxed.** The programs run with your user permissions: they can read and change your files and use the network. AiMitra does not claim otherwise.

Because of that, running code is **off by default**. Run, Terminal, project scripts and npm dev servers are refused by the Rust side until you turn on "Allow running code" in Settings and accept a native dialog. Opening a web page and Python's static file server do not need it. The same kind of dialog is shown before an MCP server command is added or changed, or a tool is set to run without asking.

These dialogs are consent, not isolation. Other actions approved inside the app window (agent file writes, a single MCP call) rely on the web view and would not hold if the web view itself were compromised.

What AiMitra does to reduce accidents:
| Protection | Where |
|---|---|
| Confirmation before running; code that looks risky (deleting files, registry, shutdown, download-and-run, encoded commands, other programs, network, infinite loops) is confirmed **every time** with the reasons listed. This scan is a heuristic and can be bypassed by obfuscated code. | `src/lib/riskScan.ts` |
| Environment variables that look like secrets (`*KEY*`, `*TOKEN*`, `*SECRET*`, `*PASSWORD*`, `AWS_*`, `GITHUB_*`, `OPENAI*`, `ANTHROPIC*`, `HF_*`, ...) are removed before starting generated code, terminals, `npm` and dev servers. | `src-tauri/src/exec_policy.rs` |
| Time limit and output cap for in-app Run; on timeout the whole process tree is stopped. A program that deliberately detaches itself can survive. | `runner.rs`, `proc.rs` |
| Fixed command table (by file type, `npm run dev`, `npm start`, Python static server). Commands are never taken from model text. A project's own `package.json` script body does run when you start `npm run dev`, as with any npm project. | `main.rs`, `workspace.rs` |
| Projects live only under `Documents/AiMitra Projects`; paths are checked against `..`, absolute paths and symlink escapes. | `safe_relative_path`, `workspace.rs` |
| "Delete" in the Workspace moves files to `.aimitra/trash`. Snapshots are taken before edits. | `workspace.rs` |
| Agent Mode has no shell tool; every file change needs your approval and shows a diff. | `src/lib/agent.ts` |
| Dev server and llama-server are stopped when AiMitra quits. | `main.rs` |

## Known gaps (tracked, not hidden)
1. **No OS-level isolation** for generated code. A real fix on Windows is a Job Object / AppContainer (memory, process and UI limits, file access control). It needs a new dependency and testing on Windows hardware, so it is on the roadmap, not claimed.
2. **No Content-Security-Policy** yet. The live preview runs in a sandboxed iframe, but a strict app-wide CSP would block the preview's inline scripts, so the preview must first move to a separate origin. A CSP that has not been tested on a real Windows build could blank the app, so it is deferred rather than guessed.
3. The installer is **unsigned**, so Windows SmartScreen warns on first run.
4. Model files are checked by size, GGUF header and the SHA-256 published by Hugging Face. If Hugging Face does not return a hash, the file is accepted unverified. The project does not yet ship pinned hashes. The llama.cpp engine is refused unless it matches the digest GitHub publishes (both come from GitHub, so this detects corruption, not a compromised release).
6. No memory, CPU or process-count limits on started programs (no Job Object, AppContainer or Linux namespaces).
7. The local API has no token: any program on your computer can use the loaded local model through it.
8. Git hooks in a project you open run when you commit from the Workspace, as with any git client.
5. Unused Tauri plugins are still compiled in (the capability file grants the frontend none of them). Removing them requires regenerating `Cargo.lock`.

## Reporting a problem
See [SECURITY.md](../SECURITY.md).
