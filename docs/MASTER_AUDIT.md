# Master audit (December 2026, base commit 44b8f46)

This pass concentrated on security and reliability of the Rust side. Areas listed under
"Not audited" were not reviewed; nothing here says they are fine. `PROJECT_AUDIT.md` is older.

## Baseline
`npm test` 92/92, `npm audit` 0, `cargo test` 234 passed, `cargo fmt` and `clippy -D warnings`
clean, `cargo audit` 9 vulnerabilities and 8 warnings.

## Findings

| ID | Pri | File | Evidence | Impact | Fix | Verification | Status |
|---|---|---|---|---|---|---|---|
| F1 | P0 | `src-tauri/src/runner.rs`, `workspace_commands.rs`, `projects.rs` | Programs start with the user's rights; only a web-view confirmation | AI code can read, delete and send anything | Off by default, enforced in Rust, native dialog to enable | `consent` unit test; dialog needs a desktop check | Mitigated; still no sandbox |
| F2 | P1 | `src-tauri/src/hub.rs` | `mcp_set_config` accepted any command from the web view | Program execution without consent | Native confirmation for new commands and auto-allow | `new_or_changed_commands_need_consent` | Implemented; desktop check pending |
| F3 | P1 | `src-tauri/core/Cargo.toml` | `cargo audit` on `zip`, `quick-xml`, `lopdf` | Crafted documents could crash or exhaust memory | Upgrade; handle XML entities separately | Tests, `entities_survive_in_slide_text`, `cargo audit` | Verified |
| F4 | P1 | `workspace_commands.rs` | `String::truncate` on a log line | Panic on multi-byte text | Cut at a character boundary | `truncating_never_splits_a_character` | Verified |
| F5 | P1 | `runner.rs`, `workspace_commands.rs` | Only the direct child was killed; no-op `kill_tree` outside Windows | Orphaned servers and programs | Process groups / `taskkill /T` | `a_timeout_also_stops_programs_the_code_started` (Linux) | Verified on Linux; Windows untested |
| F6 | P1 | `runner.rs` | `wait_with_output` buffered all output | Memory exhaustion | Capped reader | `long_output_is_truncated_while_it_is_read` | Verified |
| F7 | P1 | `engine.rs` | Engine zip checked only for length and `PK` | Corrupt or altered engine executed | Require GitHub's digest | `a_download_must_match_the_published_digest` | Verified logic; live install untested |
| F8 | P2 | `engine.rs`, `main.rs` | Settings written in place; new fields would fail to parse | Lost settings | Atomic write, defaults, backup | `settings_saved_by_an_older_version_still_load` | Verified |
| F9 | P2 | `projects.rs`, `engine.rs`, `workspace.rs` | `cmd /C start <file>`; relative engine paths; repo `fsmonitor` | Unintended program execution | Removed each route | Build; Windows check pending | Implemented |
| F10 | P2 | `src-tauri/tauri.conf.json` | No Content-Security-Policy | No second line of defence against injected script | Move live preview to its own origin, then add CSP | Desktop test | Open |
| F11 | P2 | `src-tauri/src/main.rs` (model registry) | `sha256: String::new()` | Verification depends on the server returning a hash | Pin hashes | Download test | Open |
| F12 | P2 | `projects.rs`, `runner.rs` | `.bat` launchers still started with `cmd /C start` | Paths containing `&` may misbehave | Start the script without `cmd` parsing | Windows test | Open |

## Not audited in this pass
React UI and accessibility, agent planning loop, provider streaming and retry behaviour, RAG
relevance and citations, project index, database migrations.
