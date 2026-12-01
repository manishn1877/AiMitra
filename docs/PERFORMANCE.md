# Performance on small computers

AiMitra runs models on the CPU only. What it does to keep older machines usable:

- Streamed tokens reach the screen in batches (about 15 updates per second) instead of one redraw per token, and finished messages are not re-rendered while a new reply streams.
- `llama-server` runs one slot with a bounded context; thread count defaults to the machine's physical cores (adjustable in Settings).
- Models can be unloaded when idle or when the window is minimised (Settings → power).
- The project index is built incrementally; large or binary files are skipped.

## What has NOT been measured
The numbers below must be filled in by a person with the hardware. Until then AiMitra makes no speed claims.

| Machine (CPU / RAM) | Model | Load time | Tokens per second | Notes |
|---|---|---|---|---|
| _4 GB_ | Qwen2.5 Coder 1.5B | | | |
| _8 GB_ | Qwen2.5 Coder 1.5B | | | |
| _16 GB_ | Phi-3 Mini | | | |
| _32 GB_ | Phi-3 Mini | | | |

How to measure: load the model, ask "Write a Python function that checks if a number is prime, with comments", and read tokens/second in the status bar. Repeat three times and write down the median. Note the Windows version and what else was running.
