# Security Policy

AiMitra runs entirely on your computer. It does not send your prompts or code anywhere.
The only network traffic is downloading models from Hugging Face and the llama.cpp engine from
GitHub, both on your request.

## Reporting a vulnerability

Please do **not** open a public issue for a security problem. Use GitHub's private
reporting instead: **Security → Report a vulnerability** on this repository.
Include the steps to reproduce and the AiMitra version. You will get a reply within a few days.

## Things to know

- The "Run" button on code blocks executes Python or JavaScript **on your machine** after a one-time
  confirmation. Only run code you have read.
- Models are downloaded only from addresses listed in AiMitra's built-in model registry.
