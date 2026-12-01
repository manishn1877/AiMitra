# Architecture

AiMitra is a Tauri v2 desktop app: a React + TypeScript window talking to a Rust backend, which starts and talks to `llama-server` (from llama.cpp) running on the same computer.

```
React UI (src/)  <--invoke / events-->  Rust backend (src-tauri/src/)  <--HTTP 127.0.0.1-->  llama-server  -->  GGUF model
                                              |
                                              +-- local files: models, chats (browser storage), projects, snapshots, Git (CLI)
```

## Backend modules (`src-tauri/src/`)
| File | Responsibility |
|---|---|
| `main.rs` | App state, settings, model registry, download manager, load/unload of models, local OpenAI-style API server, app start/exit. |
| `chat.rs` | `chat_stream` (streams tokens as `chat:token` events), `stop_chat`, history trimming, context size, attached text files. |
| `engine.rs` | Detects and installs the llama.cpp engine (Windows CPU build) from the latest GitHub release. |
| `runner.rs` | "Run" and "Terminal" for Python/JavaScript snippets (time limit, output cap, secret-free environment). |
| `projects.rs` | Saving multi-file projects under `Documents/AiMitra Projects`, opening in VS Code, running a project file. |
| `project_commands.rs`, `project_index.rs` | Project Intelligence: local BM25 keyword index of a folder and the commands that use it for chat. |
| `workspace.rs` | Std-only file logic for the Workspace tab: safe paths, explorer, atomic save, trash, snapshots, diff, Git, dev-server detection. |
| `workspace_commands.rs` | Tauri commands around `workspace.rs` plus the dev-server process. |
| `exec_policy.rs` | Which environment variables are removed before starting child programs. |
| `power.rs` | Thermal / idle / minimize unloading and CPU limits for low-power machines. |

Modules were split out of one large `main.rs` as a pure move (see `CHANGELOG.md`). New code should go into a module, not back into `main.rs`.

## Frontend (`src/`)
- `App.tsx`: sidebar, pages (Chat, Workspace, Agent, Models, Settings), engine banner, model loading, shortcuts.
- `components/`: `ChatPanel`, `MessageContent` (Markdown + highlighted code blocks with Copy/Run), `WorkspacePanel`, `AgentPanel`, `ModelSelector`, `SettingsPanel`, `LivePreview`, ...
- `lib/`: pure, tested logic (`chatTools`, `markdown`, `highlight`, `agent`, `riskScan`, `slashCommands`, `workspaceTools`, `batcher`, ...) and zustand stores (`chatStore`, `projectStore`, `agentStore`, `prefs`).
- `hooks/useChat.ts`: calls `chat_stream`, batches tokens for the screen.

## Data flow: a chat reply
1. `ChatPanel` builds the prompt (slash command, attachments, optional project context) and calls `useChat().send`.
2. `chat_stream` trims history to the model's context, adds the system prompt, and POSTs to `llama-server` (`/v1/chat/completions`, streaming).
3. Tokens arrive as SSE, are emitted as `chat:token` events, and are shown in batches. Stop closes the HTTP connection.

## Data flow: Agent Mode
`AgentPanel` asks the model for ONE action per step (`list_dir`, `read_file`, `write_file`, `finish`), parses it (`agent.ts`), runs it through the Workspace commands, and waits for the user's approval before any write. Limits: 10 steps, 8 writes.

## Ports and processes
- App API server: `settings.port` (default shown in Settings). `llama-server`: `settings.port + 1`. Both bind to `127.0.0.1`.
- `llama-server` and the dev server are stopped when the app exits.

## Tests and CI
- Frontend: `npm test` (tsx + node:test). Backend: `cargo test`. CI also runs `cargo fmt --check`, `clippy -D warnings`, builds, and Tauri builds for Linux and Windows.
- `workspace.rs`, `exec_policy.rs` and `project_index.rs` use only the standard library so they can be unit-tested without the Tauri toolchain (`rustc --test`, with `--cfg local_check` for `workspace.rs`).
