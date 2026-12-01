# Final project report (as of 1 December 2026)

This report separates **what exists in the code and passed automated checks** from **what has only been written, not run on real hardware**, and from **what is still open**. It is not a claim that AiMitra 1.0 is finished.

## Delivered and checked by CI
CI = Frontend type-check + build + tests, Backend `cargo fmt`, `clippy -D warnings`, build and tests, and Tauri builds on Linux and Windows. Every item below was merged only after those checks passed.

| Area | What exists |
|---|---|
| Reliability | Streaming chat with Stop; resumable, verified model downloads; automatic engine install; model switching and auto-activation; local API guard; engine stopped on exit. |
| Chat | History/search/export, attachments, slash commands, Markdown + syntax highlighting, chat-size meter. |
| Code | Copy / VS Code / Terminal / Run with risk warnings; multi-file projects; live preview. |
| Project Intelligence | Local BM25 index, relevant-file context with references. |
| Workspace (Phase 3) | Explorer, editor, trash, snapshots + restore, diff, Git status/commit, dev server. |
| Agent (Phase 4) | Bounded, approval-gated, no shell tool, history. |
| Security (Phase 5) | Secret-free child environments, risk scan, honest security model. |
| UI/UX (Phase 7, partial) | Shortcuts, focus, reduced motion. |
| Structure (Phase 8) | `main.rs` split from 4,300 to about 2,300 lines into modules. |
| Tests (Phase 9) | Frontend: 61+ tests; Rust unit tests incl. 13 for `workspace.rs`, 3 for `exec_policy.rs`; command-contract test; weekly audit workflow. |
| Performance (Phase 10) | Token batching, memoized rendering. No benchmark numbers claimed. |
| Docs (Phase 11) | Architecture, installation, user guide, model guide, troubleshooting, development, release checklist, performance, roadmap, distribution, security model. |

## Written but NOT run on real hardware
Nothing in this project has been exercised on a physical Windows machine by the author of this code (the work was done in a Linux cloud sandbox). That includes the installer, engine download, model download and activation, streaming UI, Stop, terminal windows, project run, live preview, Workspace panels, dev server, Agent runs with a real model, the Markdown/highlighting appearance, and the quit-kills-llama-server behaviour. The CI builds prove it compiles and unit tests pass, not that it works well. The checklist in `docs/RELEASE_CHECKLIST.md` is the test plan.

## Open items
| Item | Why open |
|---|---|
| Real sandboxing of generated code | Needs a Windows Job Object/AppContainer (dependency + testing). Documented as unsandboxed. |
| Content-Security-Policy | Untested CSP could blank the app; preview must move to its own origin first. |
| Unused Tauri plugins | Removal needs `Cargo.lock` regeneration. |
| Registry SHA-256 values | Only the Hugging Face–published hash is checked; no pinned hashes. |
| 0.5B model | Needs a verified URL. |
| In-app interactive terminal | Not built; separate console windows are used. |
| Full UI redesign, dark-mode audit, benchmarks on 4/8/16/32 GB | Need a person with the hardware and a display. |
| Signed installer, macOS/Linux packages, WinGet/Chocolatey submission, website, directory listings | Need credentials, payments or accounts only the maintainer has. See `docs/DISTRIBUTION.md`. |
| Release after v0.2.0 | Not cut yet; the latest published installer predates most of this work. |

## Recommended next steps
1. Build a pre-release from `main` and run the manual test list on a clean Windows machine.
2. Fix what that finds, then cut v0.3.0 with checksums.
3. Then pursue code signing and the package-manager submissions.
