# Project status (29 December 2026)

## Live
- Web app: <https://aimitra-web.manishn1877.workers.dev> (Cloudflare Worker, Supabase, 50 messages per account)
- Desktop: [v0.5.0-beta.1](https://github.com/manishn1877/AiMitra/releases/tag/v0.5.0-beta.1), Windows, unsigned

## Still to check by hand
- [ ] Install v0.5.0-beta.1 on a Windows PC and go through [RELEASE_CHECKLIST.md](RELEASE_CHECKLIST.md)
- [ ] Sign in to the web app with Google, then with GitHub
- [ ] Send a web message after the 26 December fix and confirm the reply is saved

## Not built
In-app terminal, code signing, macOS and Linux installers, sandbox for generated code,
meaning-based search improvements, VS Code extension, tested 0.5B model.

## Maintenance
- Dependabot pull requests are open for review.
- Supabase pauses a free project after a week without use; resume it in the Supabase dashboard.
- `src-tauri/.cargo/audit.toml` lists one advisory exception and why.
