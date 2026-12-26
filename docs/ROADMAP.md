# Roadmap

Honest status of what is built, what is unproven, and what is next.

## Built (needs real-hardware testing on Windows)
Streaming chat, model download/resume/verify, automatic engine install, chat history, Copy/VS Code/Terminal/Run, multi-file projects with live preview, Project Intelligence (local keyword index), Workspace (explorer, editor, Git, snapshots, dev server), Agent Mode (approval-gated), slash commands, Markdown and syntax highlighting, keyboard shortcuts.

A chat-only web version (`web/`) with sign-in is deployed; its chat still needs real-world testing.

## Next (small)
- A tested 0.5B model option for 2-4 GB machines (needs a verified download URL).
- Pin SHA-256 values for the registry models.
- In-app terminal (today commands open a separate console window).
- Syntax highlighting inside the Workspace editor; multiple open files.
- Dark/light audit with screenshots; responsive layout for narrow windows.

## Next (needs outside help)
- Code-signed installer (certificate).
- macOS and Linux installers (hardware, accounts).
- Real sandboxing for generated code (Windows Job Object / AppContainer) and an app-wide Content-Security-Policy (needs the preview moved to its own origin).
- Remove unused Tauri plugins (regenerate `Cargo.lock`).
- Embedding-based project search; VS Code extension.

## Not planned
The desktop app sending code or chats to a cloud service on its own (the separate web version is cloud-based by nature), telemetry, auto-pushing to Git.
