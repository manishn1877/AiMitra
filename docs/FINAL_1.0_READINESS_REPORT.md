# 1.0 readiness report (December 2026)

## Verdict: ready for further beta testing. Not a release candidate.

The mission this report answers is much larger than what has been done so far.

## Condition at the start
0.4.0-beta.1: all existing tests passed, 9 `cargo audit` vulnerabilities, code execution with no
isolation and on by default.

## Done
See `MASTER_AUDIT.md` (F1 to F9) and `CHANGELOG.md` under Unreleased. New modules: `consent.rs`,
`proc.rs`.

## Tests (Linux, cloud container)
`cargo test`, `cargo fmt --check`, `clippy -D warnings`, `cargo audit` (no vulnerabilities,
warnings remain), `npm run build`, `npm test`. GitHub CI run 51727302941 on commit c2fcb16 passed all jobs,
including the Windows and Linux app builds.

## Status
| Area | Status |
|---|---|
| Dependency vulnerabilities | VERIFIED |
| Code execution off by default | IMPLEMENTED (desktop dialog not exercised) |
| Process cleanup | VERIFIED on Linux, UNVERIFIED on Windows |
| OS sandbox (Job Object, AppContainer, namespaces) | NOT IMPLEMENTED |
| Content-Security-Policy | NOT IMPLEMENTED |
| Providers, agents, RAG, project intelligence, workspace, UX | NOT AUDITED in this pass |
| Browser smoke tests in CI | NOT IMPLEMENTED |
| Performance measurements | UNVERIFIED |
| Hardware tests on 4, 8, 16, 32 GB | BLOCKED (needs real machines) |
| Signed installer | BLOCKED (needs a certificate) |

## Needs the owner
1. On Windows: turn on "Allow running code", check Cancel keeps it off, run a snippet, start and stop
   a dev server, add an MCP server, install the engine.
2. Fill in the table in `PERFORMANCE.md`.
3. Obtain a code-signing certificate.
