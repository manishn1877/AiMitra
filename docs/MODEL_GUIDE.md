# Choosing a model

All models are 4-bit GGUF files downloaded from public Hugging Face repositories and checked (file header, size, and the SHA-256 published by Hugging Face when available) before use.

| Model | Download | RAM to plan for | Notes |
|---|---|---|---|
| Qwen2.5 Coder 1.5B | 1.1 GB | about 3 GB | Best default for coding on a CPU. |
| DeepSeek Coder 1.3B | 0.9 GB | about 2.5 GB | Smallest option; community GGUF. Check its license. |
| Phi-3 Mini 4K | 2.4 GB | about 4 GB | Better at explanations and chat, slower, 4K context. |

RAM figures are planning numbers from the model registry, not measurements. The model list marks models that may not fit your computer.

## Tips for small machines
- Close other programs before loading a model; a model that needs 3 GB on a 4 GB computer will be slow because Windows starts swapping.
- Keep **context length** at 2048-4096 unless you need long files. Longer contexts use more RAM.
- Small models make mistakes. Ask for one small change at a time, use `/fix` with the error message, and read code before running it.
- Agent Mode works best with the 1.5B+ models; if it replies in the wrong format three times it stops by itself.

## Adding models
The registry lives in `src-tauri/src/main.rs` (`get_model_registry`). Only add a model whose download URL you have opened in a browser from the original repository. A pull request is welcome; include the file size and, if possible, the SHA-256.
