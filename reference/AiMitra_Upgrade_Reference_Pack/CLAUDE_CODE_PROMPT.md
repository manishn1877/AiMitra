# Claude Code task — Upgrade AiMitra using the curated Jan + LobeHub research

You are working inside the existing `AiMitra` repository. This is an implementation task, not a report-only task.

## Inputs
1. Read `UPGRADE_ANALYSIS.md` in this pack completely.
2. Inspect `jan-reference/` source files and retained Jan Apache-2.0 license.
3. The LobeHub findings in the analysis are architectural summaries. The original uploaded `lobehub-canary.zip` is governed by the LobeHub Community License; do not copy, port, or adapt substantial LobeHub code. Implement independently from the high-level patterns only. If the original ZIP is available in a local reference folder, inspect it for understanding and verify its license, but do not transplant code.
4. Inspect the current AiMitra repository source, tests, docs, Cargo.toml, package.json, CI workflows, and git status. Source code and tests take precedence over stale handoff notes or plans.

## Mandatory first steps
- Run `git status`, inspect current branch/HEAD and make a safe checkpoint branch before edits. Never discard user changes.
- Read `README.md`, `docs/ARCHITECTURE.md`, `docs/ROADMAP.md`, `docs/SECURITY_MODEL.md`, `ENHANCEMENT_PLAN.md` and relevant implementation files.
- Build a feature inventory: mark each requested capability as already implemented, partial, missing, or unsafe/unverified. Do not duplicate existing functionality.
- Confirm exact current capabilities by tracing UI -> Tauri command -> Rust implementation -> tests. Do not trust README claims alone.
- Produce a short architecture/implementation plan in `docs/UPGRADE_FROM_JAN_LOBEHUB.md`, then continue into implementation without waiting for approval for ordinary engineering decisions.

## Product direction
AiMitra must remain a small, private, local-first Tauri v2 desktop assistant for modest Windows laptops (4–8 GB RAM, CPU-only). Keep Rust as the privileged backend and React/TypeScript as the UI unless there is a compelling measured reason otherwise. Do not migrate to Electron or import either reference monorepo.

## Implement in this priority order

### A. Security and agent reliability
- Audit Agent Mode and all workspace/process/file commands.
- Enforce authorization in Rust, not only in React. Bind each approval to the exact tool, arguments or argument hash, thread/run, and expiry; consume one-time grants exactly once.
- Add explicit deny/revoke and an audit trail. Read-only tools may be low friction; file writes, terminal/process execution, network access, MCP tools and destructive actions need scoped confirmation.
- Enforce step, time, tool-call, file-size, output-size and cancellation budgets.
- Show a clear run timeline: plan/read/propose/approval/execute/verify/finish. Preserve diff-before-write and add post-write verification.
- Do not turn on automatic shell execution. Do not claim OS sandboxing unless implemented and tested on Windows.

### B. Local document intelligence and hybrid retrieval
- Add parsers for PDF, DOCX, PPTX, XLSX/CSV, HTML, Markdown, plain text and source code, using maintained Rust crates where practical.
- Validate extension, MIME/signature, file size and archive expansion limits. Avoid zip bombs and path traversal.
- Preserve source metadata: file name, relative path, page, sheet, heading or line range.
- Chunk with configurable size/overlap. Store metadata/chunks locally in SQLite with migrations and indexes.
- Keep current BM25/keyword project index working. Add optional vector embeddings and similarity search only when resource budget permits; use lexical fallback if embedding model or vector extension is unavailable.
- Prefer hybrid ranking and deduplicate results. Cite file/page/line in answers. Add reindex, delete, ignored folders and indexing status UI.
- Never load an entire large document into the prompt. Retrieve bounded relevant chunks only.

### C. Skills and transparent memory
- Implement project-scoped and user-scoped Markdown memory with safe names/paths, explicit user review/edit/delete, a generated compact index and a hard prompt-token budget.
- Do not persist sensitive personal information by inference. Ask before saving user-specific facts where appropriate.
- Add reusable `SKILL.md` workflows with YAML frontmatter (name, description, enabled, user-invocable/model-invocable). Skills are instructions; do not execute bundled scripts without a separate permission flow.

### D. Provider abstraction and diagnostics
- Introduce a small typed provider interface around the existing llama.cpp implementation. Keep the existing local provider as default and preserve existing settings/data.
- Add local Ollama and LM Studio adapters only if they can be delivered without large dependencies and with real connection tests.
- Add generic OpenAI-compatible remote provider as an explicit opt-in. Clearly tell the user when prompts/files leave the computer. Keep API keys in OS-protected storage where available; never log secrets.
- Add provider health checks, model discovery, capability metadata, normalized errors, retry/cancel, time-to-first-token, duration and tokens/sec where available.
- Do not claim support for Anthropic/Gemini/etc. merely because a protocol converter exists. Add each provider only with a working adapter and tests.

### E. UX polish
- Improve navigation and feature discoverability without crowding chat.
- Add focused pages/panels for documents, memory, skills, agent activity and provider diagnostics.
- Improve accessibility, keyboard navigation, responsive layouts, empty/loading/error states, and dark/light theme consistency.
- Respect reduced-motion settings and keep animations subtle.

## Engineering constraints
- Use the smallest set of dependencies that solves the problem. Avoid pulling in large Jan/LobeHub dependency trees.
- Keep low-RAM/CPU operation first-class. Vector search and embedding models must be optional and lazy-loaded.
- Keep the app offline-capable. Cloud is optional, never silently selected.
- Preserve existing chats, settings, models, projects, snapshots and user files. Add versioned migrations and backup/rollback for storage changes.
- Keep AiMitra's MIT licensing. If adapting Jan code, preserve its Apache-2.0 notices and mark modifications. Do not incorporate LobeHub source code without the required commercial/derivative-work permission.
- Do not add fake UI, placeholder providers, mocked production features or hard-coded demo data.
- Do not delete working features or rewrite the whole application unnecessarily.

## 30 MB deliverable rule
The 30 MB limit applies to the exported source bundle/attachment, not to the local working directory. Keep the deliverable source bundle under 30 MB by excluding `node_modules`, Rust `target`, `dist`, `.git`, model weights, caches, logs, installers and generated build artifacts. Keep the repository's actual lockfiles and manifests intact. If legitimate source changes exceed 30 MB, split into `AiMitra-Upgrade-Part-01.zip`, `Part-02.zip`, etc., each below 30 MB, with a manifest listing every included file. Never truncate source files or silently omit required files. Do not include the original Jan/LobeHub archives in the output.

## Verification gates
- Run all available frontend tests, Rust tests, `cargo fmt --check`, `cargo clippy -- -D warnings`, frontend build and Tauri build where the environment supports them.
- Add tests for authorization bypass attempts, approval expiry/revocation, path traversal, oversized files/archive expansion, chunking boundaries, retrieval citations, provider errors/timeouts/cancellation, memory budget and settings migrations.
- If local environment cannot build, state exactly what was run and what must be verified in CI/Windows. Never claim unrun tests passed.
- Check `git diff`, `git status`, dependency changes, generated files and bundle size.

## Final deliverables
1. Working AiMitra source changes in the current repository.
2. `docs/UPGRADE_FROM_JAN_LOBEHUB.md` describing what was reused conceptually, what was already present, and what was added.
3. Updated architecture/roadmap/user docs.
4. Tests and exact results.
5. A source-only upgrade archive below 30 MB (or numbered parts if required), plus `MANIFEST.txt` and build/run instructions.
6. A concise report of incomplete items and risks.

Do not stop after planning. Implement the highest-priority coherent features, test them, and leave the repository in a clean, reviewable state. Do not push or publish a release unless I explicitly ask.
