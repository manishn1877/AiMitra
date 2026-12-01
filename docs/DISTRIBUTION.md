# Distribution tracker

Only items that really happened are marked done. "Prepared" means files exist in this repository but nothing was submitted.

| Channel | Status | What is missing / next step |
|---|---|---|
| GitHub Releases (Windows `.exe`, `.msi`) | **Done** for v0.2.0 | Releases after v0.2.0 are not published yet. Add SHA-256 checksums to each release's notes (see RELEASE_CHECKLIST). |
| Release automation | **Done** | `release.yml` builds the Windows installer on a `v*` tag. |
| WinGet | Prepared: `packaging/winget/` (v0.2.0, real SHA-256) | Not validated with `winget validate`, not submitted. Needs a pull request to `microsoft/winget-pkgs` by the maintainer (a person with a GitHub account must submit it and answer review comments). |
| Chocolatey | Prepared: `packaging/chocolatey/` | Not packed or tested. Needs a chocolatey.org account + API key (credentials only the maintainer has) and moderation approval. |
| Scoop | Not started | Scoop prefers portable zips; there is no portable build yet. |
| Windows code signing | **Blocked** | Needs a code-signing certificate (paid) so SmartScreen stops warning. |
| macOS build | **Blocked** | Needs a Mac for testing, an Apple Developer account for signing/notarisation, and a way to ship `llama-server`. |
| Linux packages (AppImage/deb) | Not started | Tauri can build them in CI; llama-server must be installed separately or bundled. Untested. |
| Website / landing page | Not started | GitHub Pages from `docs/` is the cheapest option. |
| Directories (AlternativeTo, Product Hunt, awesome lists, Hacker News, Reddit, dev.to, X) | Not started | Posting needs the maintainer's accounts. The launch kit given earlier lists the text for each. |
| Funding (GitHub Sponsors, Open Collective) | Not started | Needs the maintainer to enable it; no payment details are handled by this project. |

## Updating the prepared manifests for a new release
1. Publish the release, then download the `.exe` and compute `sha256sum`.
2. Replace the version, URL and checksum in `packaging/winget/*.yaml` and `packaging/chocolatey/**`.
3. Validate (`winget validate`, `choco pack`) on Windows before submitting.
