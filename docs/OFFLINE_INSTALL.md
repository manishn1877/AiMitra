# Installing AiMitra with no internet

AiMitra runs fully offline once installed. This guide shows how to set it up on a
computer that has **no internet at all**, using a USB stick (or any shared folder)
filled by someone who does have a connection: a friend, a school, a library, a
community centre.

> Status: this path is new in the next release and has been verified by automated
> tests of the file-handling code only. It has not yet been tried on real hardware.
> If something fails, please open an issue and include the message shown in the app.

## What you need

Three things, about 1.5 to 3 GB in total:

| # | File | Where to get it (on a computer with internet) |
|---|------|-----------------------------------------------|
| 1 | AiMitra installer (`AiMitra_…_x64-setup.exe`) | [Releases](https://github.com/manishn1877/AiMitra/releases) |
| 2 | Engine: llama.cpp for Windows, **CPU x64** zip (`llama-…-bin-win-cpu-x64.zip`) | [llama.cpp releases](https://github.com/ggml-org/llama.cpp/releases) |
| 3 | A model file ending in `.gguf` (for example `qwen2.5-coder-1.5b-instruct-q4_k_m.gguf`, about 1.1 GB) | The link shown for that model in AiMitra's model list, or [Hugging Face](https://huggingface.co/Qwen/Qwen2.5-Coder-1.5B-Instruct-GGUF) |

Keep the model's **original file name**. AiMitra recognises it by name.

Optional but recommended: on the connected computer, compute each file's SHA-256 so
you can compare it later (PowerShell: `Get-FileHash <file> -Algorithm SHA256`).
`scripts/make-offline-pack.ps1` does the downloading and checksums for you
(untested helper, see its header).

Copy the three files to the USB stick.

## On the offline computer

1. **Install AiMitra.** Run the installer from the stick. Windows may warn about an
   unknown publisher because the installer is not code-signed yet.
2. **Add the engine.** Open AiMitra. On the "engine missing" banner choose
   **No internet? Use a file** and pick the engine `.zip`. (If you already unpacked it,
   choose **Use a folder** and pick the folder that contains `llama-server.exe`.)
3. **Add the model.** Open the model list, find **No internet? Install from a file**,
   click **Choose model file…** and pick the `.gguf`.
   AiMitra checks the file name and size, checks that it is a real GGUF file, shows
   its SHA-256 (compare with the one you noted), and activates it.
4. Start chatting. Nothing else needs a connection.

## Sharing with others

Once one computer is set up, copy the same three files to the next stick. Anyone can
repeat this guide. If you run a school, library or community group, keeping one
prepared stick is the cheapest way to bring a local AI assistant to many people.

## Low-memory computers

- 4 GB RAM: use a model of about 1 GB or smaller, close other programs.
- Prefer `Q4_K_M` quantised files; larger files need more memory.
- See [MODEL_GUIDE.md](MODEL_GUIDE.md) and [PERFORMANCE.md](PERFORMANCE.md).

## Troubleshooting

| Message | Meaning |
|---------|---------|
| "not a model AiMitra knows" | The file name is not in the model list. Re-download using the original name. |
| "file looks too small" | The download was cut off. Copy or download it again. |
| "not a valid GGUF file" | The file is damaged or not a model. |
| "checksum mismatch" | The file differs from the expected one. Do not use it; get a fresh copy. |
| Engine "not found" after import | Pick the zip for **CPU x64**, or the folder that contains `llama-server.exe`. |

More help: [TROUBLESHOOTING.md](TROUBLESHOOTING.md).
