# AiMitra upgrade analysis: Jan + LobeHub + current AiMitra

Prepared from the uploaded `jan-main.zip` and `lobehub-canary.zip`, and the public `manishn1877/AiMitra` main branch inspected on 18 Dec 2026. This is a curated engineering brief, not a wholesale source merge.

## 1. Current AiMitra baseline (verified from repository README, architecture, roadmap and source tree)

AiMitra is already a Tauri v2 desktop app using Rust + React/TypeScript + Vite + Zustand + llama.cpp. It is explicitly designed for private, CPU-only use on 4–8 GB RAM laptops. Its current repository includes:

- Local GGUF model registry/download and llama.cpp engine lifecycle, low-RAM settings and idle unloading.
- Streaming chat, stop/regenerate, history/search/rename/export, attachments, Markdown and code highlighting.
- Local OpenAI-compatible API on loopback and protocol conversion modules for Chat Completions, Responses and Messages formats.
- Project Intelligence based on a local keyword/BM25 index with file/line evidence.
- Workspace file explorer/editor operations, Git status/diff/commit, snapshots and dev-server detection/preview.
- An approval-gated Agent Mode that reads files and proposes writes with diffs; current README says it cannot run commands.
- Slash commands, context meter, keyboard shortcuts, offline model/engine import, voice dictation (WebView speech recognition caveat), feedback and Lotus loading UI.

Important: do not rebuild these existing features or replace the Tauri/Rust architecture just to resemble Jan or LobeHub. Confirm actual source code before changing anything. `MEMORY.md` is a handoff and may be stale; current source + tests + CI take precedence.

## 2. What Jan contributes

Inspected Jan source areas include extension manifests and permission schemas, extension consent, RAG parser/tools/settings, SQLite vector storage, agent consent/grant handling, Markdown memory notes/indexing, skills, and tool permission gates.

Useful patterns for AiMitra:

1. **Permissioned modular extensions:** a manifest declares identity, version, API compatibility and requested permissions. Present a human-readable permission diff before enabling an extension. Use explicit per-tool grants, revocation, and one-time/thread/persistent scopes; default to least privilege.
2. **Document ingestion pipeline:** separate parsing from retrieval. Extract text from PDF, DOCX, PPTX, XLSX/CSV, HTML, Markdown and source files; validate file type/size; return structured errors; chunk with configurable size/overlap and preserve filename/page/line metadata.
3. **Local vector retrieval:** persist embeddings/chunks in SQLite, try an ANN extension when available, and fall back to linear cosine similarity without making the extension mandatory. Keep AiMitra's current BM25 index as a fallback/hybrid retrieval channel.
4. **Useful RAG settings:** maximum file size, chunk size/overlap, top-K, similarity threshold and automatic/inline/embedding ingestion modes.
5. **Durable, bounded memory:** Markdown notes under user/project scopes, a generated compact index, explicit user controls, recency, safe path validation, and a strict prompt-token budget. Never silently infer or persist sensitive user facts.
6. **Reusable skills:** folder-based `SKILL.md` with YAML frontmatter, description and invocation controls. Keep skills as instruction resources, not arbitrary executable code by default.
7. **Consent enforcement at execution time:** do not rely only on UI confirmation. The backend executor must verify a matching authorization for the exact tool/call/thread before running it.

Curated Jan source files are included under `jan-reference/`. Jan's upstream license is Apache-2.0; its attribution request is retained. If adapting code, preserve copyright/license notices and document modifications.

## 3. What LobeHub contributes (architectural analysis; no LobeHub source code redistributed)

The uploaded LobeHub canary archive contains a very large TypeScript monorepo, an Electron desktop app, a server/workbench, a model-runtime package, and a dedicated agent-runtime package. The inspected desktop architecture uses process separation, typed IPC, controller/service boundaries, secure secret storage, native window lifecycle, updater channels, and diagnostics. The model runtime separates provider adapters from common model operations and contains provider diagnostics/error normalization. The agent runtime uses a plan/execute loop, tool allow-lists, human intervention, security audits, usage/step/time limits, subagents, and context compression.

Useful patterns for AiMitra:

1. **Provider adapter contract:** one interface for `list_models`, `validate_connection`, `chat_stream`, `cancel`, capability metadata and normalized errors. Keep local llama.cpp as the default adapter; add optional Ollama/LM Studio/OpenAI-compatible remote adapters only when explicitly configured.
2. **Provider diagnostics:** expose provider/model, endpoint (redacted), time-to-first-token, duration, tokens/sec where available, retries/fallbacks and sanitized error details. Never log API keys or full sensitive prompts.
3. **Agent lifecycle:** explicit states for planning, reading, proposing, waiting for approval, executing, verifying and finishing. Enforce maximum steps, wall-clock deadline, tool-call budget and cancellation.
4. **Human intervention and security audits:** separate policy evaluation from UI; classify read-only, workspace-write, process-execution, network and destructive operations. Always require confirmation for high-risk operations and enforce the decision in Rust.
5. **Context compression:** estimate context usage; preserve system instructions and recent turns; summarize older turns when the context budget is reached; make compression cancellable and retain source references where possible.
6. **Typed desktop boundary:** keep privileged filesystem/process/model operations in Rust and expose narrow typed Tauri commands/events. Do not import Electron or recreate LobeHub's server stack.

**License caution:** the uploaded LobeHub archive carries the LobeHub Community License. It states that a commercial license is required to develop and distribute a derivative work based on LobeChat. Treat it as an architectural study reference only. Do not copy, port, or adapt substantial LobeHub source code into AiMitra without obtaining the required permission. Implement independently from the high-level patterns described here. Review the exact license in the original archive before any redistribution or commercial use.

## 4. Prioritized AiMitra upgrade plan

### P0 — correctness and safety (do first)
- Audit current Agent Mode and workspace commands against the source. Keep read-only operations easy; require explicit approval for writes, terminal/process execution, network access, destructive changes and external MCP tools.
- Add backend-enforced per-call authorization, approval expiry, deny/revoke, and audit events. A forged frontend event must never bypass Rust authorization.
- Add strict limits: maximum agent steps, tool calls, output bytes, file sizes, runtime and cancellation.
- Keep generated code execution clearly marked as not OS-sandboxed until Windows Job Object/AppContainer or equivalent isolation is implemented and tested.

### P1 — document intelligence + hybrid project search
- Add a local document parser and RAG pipeline for PDF, DOCX, PPTX, XLSX/CSV, HTML, Markdown and code/text.
- Store parsed metadata/chunks in SQLite. Add optional embedding model and vector index only if compatible with low-RAM operation; retain BM25 and lexical fallback.
- Hybrid retrieval: combine BM25 and vector scores, deduplicate, cap context, and cite file/page/line locations in answers.
- Add user-visible indexing status, reindex/delete controls, file size limits, ignored folders and data-retention controls.

### P2 — agent skills and durable memory
- Add project/user-scoped Markdown memory with a compact generated index and fixed context budget.
- Add SKILL.md-based reusable workflows with frontmatter, description, explicit enabled state and safe invocation rules.
- Add an agent run timeline, approval queue, diff preview, verification step and run history.
- Do not enable automatic shell execution or broad permissions by default.

### P3 — provider abstraction and diagnostics
- Refactor model calls behind a typed provider interface while preserving current llama.cpp behaviour and settings migration.
- Add local Ollama and LM Studio adapters first if practical; add OpenAI-compatible remote providers as opt-in only, clearly warning that prompts leave the device.
- Add connection tests, capability discovery, model-specific parameter support, normalized errors, retry/cancel handling and performance diagnostics.
- Do not add dozens of providers or large SDKs unless they are justified and tested.

### P4 — product polish
- Improve settings/navigation discoverability, empty states, accessibility, keyboard navigation, reduced-motion support, responsive layout and dark/light theme consistency.
- Add provider/model diagnostics view, document library, memory/skills manager and agent activity panel without overcrowding the main chat.

## 5. Constraints and non-goals

- Keep AiMitra local-first, CPU-friendly and small-install friendly. Optional cloud providers must be opt-in and visibly labelled.
- Do not migrate Tauri to Electron, do not import Jan/LobeHub monorepos, and do not copy their node_modules, target folders, models, binaries, demo assets, documentation GIFs or generated build outputs.
- Do not make semantic embeddings mandatory; provide a no-embedding path for 4 GB RAM machines.
- Do not claim real sandboxing, offline speech recognition, or provider support until implemented and tested.
- Preserve existing user data, settings and model downloads. Add migrations, backups and rollback paths before changing storage formats.
- Preserve AiMitra's MIT license. Respect all third-party license terms.

## 6. Size / delivery strategy

The two original archives are 233.06 MB and 93.03 MB compressed. They are reference repositories, not candidate source bundles to merge. This curated pack is intentionally small and contains only relevant Jan reference files plus this report and the Claude Code prompt. Keep the actual AiMitra source patch/bundle below 30 MB by excluding `node_modules/`, `src-tauri/target/`, `dist/`, `.git/`, model weights (`*.gguf`, `*.bin`, `*.safetensors`), caches, logs, installers and generated assets. Keep required source manifests and lockfiles in the working repository for reproducible builds. If the genuine source changes exceed 30 MB, split them into numbered archives/folders without omitting or truncating files.

## 7. Source references

- Jan: `packages/extension-api/src/manifest.ts`, `permissions.ts`; `extensions/rag-extension/src/tools.ts`, `settings.ts`; `src-tauri/plugins/tauri-plugin-rag/src/parser.rs`; `tauri-plugin-vector-db/src/db.rs`; `tauri-plugin-agent-tools/src/{consent,memory,skills,permissions}.rs`; `tools/gate.rs`.
- LobeHub: `apps/desktop/README.md`; `packages/model-runtime/src/{core/ModelRuntime.ts,core/providerDiagnostics.ts,core/openaiCompatible/index.ts,runtimeMap.ts}`; `packages/agent-runtime/src/{agents/GeneralChatAgent.ts,core/runtime.ts,executors/humanApprove.ts,executors/compressContext.ts,audit/createSecurityBlacklistAudit.ts,audit/defaultSecurityBlacklist.ts}`.
- AiMitra: `README.md`, `docs/ARCHITECTURE.md`, `docs/ROADMAP.md`, `ENHANCEMENT_PLAN.md`, `src-tauri/src/`, `src/components/`, `src/lib/`.
