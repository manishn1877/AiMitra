# Troubleshooting

| Problem | What to try |
|---|---|
| "No model is loaded" | Open **Models**, download one, or pick one under the message box. |
| Model activation fails | Check the message. If the engine is missing press **Install engine**. Close other programs if memory is low. |
| Engine download fails | Check your internet connection and any proxy/firewall rules for `github.com`. Retry from the banner. |
| Model download stops | Press download again: it resumes where it stopped. A failed checksum means the file was damaged; it is deleted and must be downloaded again. |
| Replies are very slow | Use a smaller model, lower context length, close other programs. CPU-only machines generate a few tokens per second. |
| "Python/Node.js was not found" | Install it and tick "Add to PATH", then restart AiMitra. |
| Git tab says Git is not installed | Install Git from git-scm.com and restart AiMitra. |
| Dev server does not start | The project needs `package.json` with a `dev` or `start` script, or an `index.html`. Tick *npm install* the first time. Needs Node.js. |
| Port already in use | Change the port in Settings (llama-server uses port + 1). |
| SmartScreen warning on install | The installer is not code-signed yet (see [SECURITY_MODEL.md](SECURITY_MODEL.md)). |
| App window blank after update | Delete the app's browser storage by reinstalling, or report an issue with the log below. |

## Reporting a bug
Open an [issue](https://github.com/manishn1877/AiMitra/issues) with: Windows version, RAM, model name, what you did, and the exact message. Never paste API keys or private code.

## Voice typing does not work

- The microphone button uses the speech service built into the app's web view. On some Windows computers it is missing, or it needs internet.
- If you see "Voice typing is not built into this computer's web view": click the message box and press **Win + H** (Windows voice typing), then speak.
- If you see "Microphone access was blocked": Windows Settings → Privacy → Microphone → allow desktop apps.
- Pick your language next to the microphone (Hindi, Tamil, Telugu, Bengali, Marathi and more).
- Reading replies aloud uses voices installed on the computer and works offline. For more languages, add voices in Windows Settings → Time & language → Speech.
- Fully offline speech recognition (a local model) is planned and not built yet.
