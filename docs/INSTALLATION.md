# Installation

## Windows 10 / 11 (recommended)
1. Open the [latest release](https://github.com/manishn1877/AiMitra/releases/latest).
2. Download `AiMitra_<version>_x64-setup.exe` (installer) or the `.msi`.
3. Run it. Windows SmartScreen may warn that the publisher is unknown, because the installer is **not code-signed yet**. Choose **More info → Run anyway** only if you downloaded it from this repository's Releases page.
4. Start AiMitra, open **Models**, download a model. It activates automatically; the first time, AiMitra also downloads the llama.cpp engine (about tens of MB).

Requirements: 64-bit Windows, about 4 GB of free RAM for the smallest models (see [MODEL_GUIDE.md](MODEL_GUIDE.md)), 2-4 GB of disk space, an internet connection for the first model and engine download. No GPU is needed.

Optional tools that unlock features: **Python** (run Python snippets), **Node.js** (run JavaScript, `npm run dev`), **Git** (Git tab), **VS Code** (open projects in it).

## No internet?

See [OFFLINE_INSTALL.md](OFFLINE_INSTALL.md) to install from a USB stick.

## macOS and Linux
There are no installers yet. Build from source ([DEVELOPMENT.md](DEVELOPMENT.md)) and install `llama-server` (part of llama.cpp) with your package manager so it is on your `PATH`. Running projects in a separate terminal window is Windows-only for now.

## Uninstall
Use Windows **Settings → Apps**. Models are stored in AiMitra's data folder and chats in the app's browser storage; delete the data folder (`%APPDATA%` / `%LOCALAPPDATA%` entries named AiMitra) if you also want to remove them. Projects you saved are in `Documents\AiMitra Projects` and are never removed automatically.
