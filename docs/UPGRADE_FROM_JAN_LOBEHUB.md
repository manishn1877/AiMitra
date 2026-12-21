# Upgrade from the Jan / LobeHub reference pack

This records what the reference pack (`AiMitra_Upgrade_Reference_Pack`) changed in AiMitra 0.4.0.
No project was restarted and no existing feature was replaced. The pre-change state is kept on the
branch `checkpoint/0.4.0-before-reference-pack`.

## Licensing
* **Jan** (Apache-2.0): used as a design reference only. **No Jan source code was copied or adapted**, so no
  Jan notice is carried in the tree. If code is ever adapted, keep its Apache-2.0 header and add a NOTICE entry.
* **LobeHub**: its Community License forbids copying code. Only the architecture ideas in the pack's notes
  were used, implemented independently.

## What already existed in 0.4.0 (not duplicated)
Provider layer (Ollama, LM Studio / OpenAI-compatible, Anthropic, Gemini; keychain keys; model discovery;
connection tests), hybrid BM25 + vector retrieval with citations (vectors only when an embedding model is
configured), memory with approval and a prompt budget, MCP policy Ask/Allow/Deny with an audit log,
summary-based compaction, SSRF guard, secret scrubbing.

## What was added
| Area | Change |
|---|---|
| Approvals | `tickets.rs`: single-use, expiring tickets bound to tool + canonical-args hash + run id. Failed redemption burns the ticket. Deny, revoke-per-run, audit of every decision. `agent_gate.rs` enforces them in Rust before web fetch and file write. |
| Writes | The backend stores the exact previewed content; apply writes only that, snapshots the old file, reads back and reports `verified`. 1 MB limit, 15 min expiry. |
| Budgets | Per-run time (15 min), web-fetch, MCP-call and write limits in the agent loop. |
| Documents | PPTX (slides + notes) and XLSX (sheets, 40-row pages) parsers with zip entry/size/path limits; HTML. Old `.doc/.xls/.ppt` get a clear "save as" error. |
| Folders | Folder ingestion (depth 8, 500 files, skips symlinks, hidden and ignored folders), re-scan that only re-indexes changed files. |
| RAG settings | Chunk size/overlap, top-k, minimum score, max file size, ignored folders, editable in Knowledge. |
| Skills | `SKILL.md` skills (frontmatter, name = folder, 64 KB limit, 8,000-char prompt budget). Applied by `/name request` in chat or loaded by the agent through `use_skill` when model-invocable. |
| Providers | Bounded retry (429/502/503/504 only, max 2 retries, `Retry-After` capped at 5 s, cancellable), time-to-first-token shown in chat and Compare. 400/401/404/500 are never retried. |
| Chat | Restored context meter, auto-open/auto-run code, voice toggles that had been lost in the 0.4.0 chat rewrite. |

## Deliberately not adopted
* **Markdown-file memory.** SQLite memory already gives transparency (approve/edit/delete), budgets and project scope.
* **Provider plugin/extension API.** Four adapters behind one trait are enough; a plugin system would add attack surface.

## Honest threat model for approvals
Tickets stop UI logic bugs, replay, argument swapping and stale approvals. They do **not** protect against a
fully compromised webview, which could ask for approval and click through it itself. Code run by "auto-run" is
not OS-sandboxed. `check_internet` still contacts huggingface.co periodically.

## Unnecessary code / dependencies (reported, not removed)
* `src/lib/chatStore.ts` is only imported for a type by `chatTools.ts`; the store itself is dead.
* npm packages with no import in `src/`: `@tauri-apps/plugin-fs`, `plugin-os`, `plugin-process`, `plugin-shell`,
  `@types/bun`, `@types/node`, `@types/react-dom`, `postcss`, `@tauri-apps/cli`. Several are used by the build
  tooling or the Rust side, so they were left alone rather than risk the release build.

## Not verified here
Real Windows hardware, the OS keychain, real cloud providers, real MCP servers and the Tauri installer build
(the llama.cpp native build is skipped in this environment).
