# AiMitra 0.4: architecture, references and known limits

## Reference projects

The brief named four reference projects but only two archives were provided: **Open WebUI** and **AnythingLLM**. The other two were not available and were not inspected. The archives were treated as untrusted data (extracted into their own folders, never executed) and read only for design ideas; no code was copied.

| Idea | Learned from | In AiMitra |
|---|---|---|
| Conversation as a message tree (parent / children / current) so edit, regenerate and fork are siblings | Open WebUI | `store/convo.rs`, branch switcher `1/2` in the chat |
| Folders, pinned, archived, search operators | Open WebUI | sidebar + `search_conversations` |
| Verify a provider before saving; several providers side by side | Open WebUI | Connections page, `provider_test` |
| Request parameters beat preset parameters | Open WebUI | `GenParams::merged_over` |
| Hybrid BM25 + vector with rank fusion; stable citation ids | Open WebUI | `vector::rrf`, `rag/retrieve.rs` |
| `{server}_{tool}` MCP naming, per-call approval | Open WebUI | `mcp/manager.rs`, approval dialog |
| Similarity threshold, top-N, ~1000/20 chunking with a metadata header | AnythingLLM | `rag/chunker.rs` (1000/150), `SearchQuery.min_score` |
| Non-destructive summary watermark for long chats | AnythingLLM | `conv_compact`, `prompt::after_watermark` |
| Tiered approval for agent tools | AnythingLLM | Ask / Allow / Deny policy + `Risk` |
| `{"mcpServers": {...}}` config shape | AnythingLLM | Tools → Configuration |
| Path-containment and SSRF checks | AnythingLLM | `netguard.rs`, `pathProblem` |
| Slash presets, sources sidebar | AnythingLLM | slash commands, source chips |

**Deliberately different:** both projects store provider keys in plain text. AiMitra stores them in the OS keychain (or an owner-only file when no keychain exists) and never writes them to the database, logs or exports. Neither project is required to run AiMitra.

## Layout

```
src/                      React 19 + TypeScript + Tailwind + zustand (UI)
  lib/api.ts              typed wrappers for every backend command
  lib/convStore.ts        conversations (backend-backed), legacy import
  lib/modelStore.ts       providers, models, selected "providerId::modelId"
  lib/agent.ts, agentKit.ts   action parser + agent presets (pure, tested)
  components/             ChatView, Sidebar, panels, ApprovalHost, CommandPalette
src-tauri/
  core/  (aimitra-core)   pure Rust, no GUI deps: providers, rag, mcp, store, secrets, netguard, prompt, analysis
  src/hub.rs, hub_data.rs Tauri commands (thin) + orchestration of one chat turn
  src/main.rs, chat.rs …  the pre-existing on-device engine (llama.cpp), workspace, voice, installer
```

One chat turn (`chat_send`): save the user message → persona + custom instructions → approved memories → document passages with citation ids → summary watermark → trim history to the context → stream from the chosen provider (`chat:token` events) → save the reply with timing and sources → return suggested memories (pending until approved).

Data: one SQLite file (`aimitra/aimitra.db`) with FTS5 for chats, documents and memories. Vectors are brute-force cosine and only exist when an embedding model is chosen.

## Security notes

- API keys: keychain; redacted `Debug`; `skip_serializing`; error strings strip URLs; tool-log arguments are masked.
- Network: remote providers must be `https` (loopback may be `http`); TLS verification is never disabled; no telemetry; the Google Fonts request was removed.
- Agents: web fetch refuses private / loopback / link-local / metadata addresses, re-checks every redirect and pins DNS; size and content-type limits; results are wrapped as data. File writes stay inside the project and need a diff approval. MCP calls that are denied never reach the server; unapproved calls time out as Deny after 120 s.
- MCP servers run with a scrubbed environment (allowlist).

## Tests (what exists, what does not)

- `aimitra-core`: 132 unit tests + 3 end-to-end tests against a mock OpenAI server; clippy clean with `-D warnings`.
- App crate: 72 pre-existing tests. Frontend: 87 tests (parsers, presets, model refs, legacy migration, shortcuts, etc.).
- UI was exercised in a headless browser against a **mocked** backend (both themes, every page, send / edit payloads). That checks rendering and the command arguments, not the Rust side.

## Known limits (honest list)

- Not run on real Windows hardware, with the real OS keychain, with real Anthropic / OpenAI / Gemini accounts or real MCP servers. Remote providers were tested only against mock servers.
- The Tauri command layer (`hub.rs`) has no direct automated test; `tests/pipeline.rs` covers the same core calls.
- Semantic search needs an embedding model you choose; keyword search otherwise.
- Scanned (image-only) PDFs have no text and are reported as such; there is no OCR.
- Image attachments are sent to providers that accept them; whether a given model can see images depends on the model.
- The agent loop uses a fenced-JSON protocol (not native tool-calling APIs); small models may need retries.
- Keyboard shortcuts are fixed, not remappable. Auto-open-in-editor / auto-run-code after replies are not carried into the new chat view.
- `check_internet` (existing status-bar indicator) contacts huggingface.co periodically; it sends no user data but is network traffic you may want to disable.
- `chatStore.ts` (old localStorage store) is no longer used by the UI and can be deleted once the 0.3 → 0.4 migration is no longer needed.
- Version number is 0.4.0 but nothing is tagged or released.

## Reference-pack additions
`tickets.rs` (approval tickets), `skills.rs` (SKILL.md store), `rag/office.rs` (PPTX/XLSX), `rag/settings.rs`
and folder ingestion live in `aimitra-core`; `agent_gate.rs` in the Tauri crate enforces tickets. Providers retry
temporary errors and report time-to-first-token. Details: `docs/UPGRADE_FROM_JAN_LOBEHUB.md`.
