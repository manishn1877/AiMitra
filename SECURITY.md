# Security Policy

With the built-in engine, prompts and code stay on your computer. Network traffic happens when you
download a model or the engine, connect a cloud provider or MCP server, let an agent fetch a web
page, or run `npm install`.

## Reporting a vulnerability

Please do **not** open a public issue for a security problem. Use GitHub's private
reporting instead: **Security → Report a vulnerability** on this repository.
Include the steps to reproduce and the AiMitra version. You will get a reply within a few days.

## Things to know

- Running code is off by default. If you allow it in Settings, the "Run" button executes Python or
  JavaScript **on your machine** with your full access. There is no sandbox. Only run code you have read.
- Cloud providers you connect receive the prompts you send to them.
- Models are downloaded only from addresses listed in AiMitra's built-in model registry.
