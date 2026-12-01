# User guide

## Chat
- Type a question and press **Enter** (Shift+Enter for a new line). **Stop** ends a reply early and keeps what was written.
- Pick the model from the list under the message box. New downloads activate themselves.
- **Slash commands**: type `/` to see them: `/explain`, `/fix`, `/tests`, `/refactor`, `/docs`, `/review`, `/convert rust`, `/project todo web app`.
- **Attach** a text/code file with the paperclip. Very long files are shortened and marked.
- Every code block has **Copy code**, **VS Code**, and, for Python/JavaScript, **Terminal** (a real console window; works with `input()`) and **Run** (inside the app, output shown below the code). Code that looks risky (deleting files, shutdown, network, other programs, ...) is confirmed every time with the reasons. Running code is **not sandboxed**: see [SECURITY_MODEL.md](SECURITY_MODEL.md).
- The "Chat size" line appears when a long chat is close to the model's memory window; start a new chat or raise the context length in Settings if your RAM allows.
- **History** in the sidebar: search, rename, export as Markdown, delete.

## Projects from chat
Ask for a multi-file project (`/project ...`). Replies with several named code blocks show a project bar: **Save project**, **Open in VS Code**, **Run**, and a **live preview** of web pages beside the chat.

## Ask about a folder (Project Intelligence)
Use the project chip under the message box to choose a folder. AiMitra indexes it locally (keyword search, nothing uploaded) and adds the most relevant files to your question; the reply lists which files were used. Binary files, `node_modules`, `.git` and similar folders are skipped.

## Workspace
Pick a project saved by AiMitra, then:
- **Files**: browse, create, rename, edit (Ctrl+S saves), and "delete" (moves to `.aimitra/trash`).
- **Git**: see changes, view a diff of any file against the last commit, commit. AiMitra never pushes.
- **Snapshots**: a copy of the project. One is taken automatically before edits; you can take one yourself, compare it with the present, and restore it (a safety snapshot is taken first).
- **Start server**: runs `npm run dev` / `npm start` or a small Python server for `index.html`, streams its log, and shows the first `localhost` address as a link. Tick *npm install* to install packages first.

## Agent
Describe a goal for one project. The model may list folders, read files and propose complete new file contents. **Each change shows a diff and waits for your Approve/Reject.** It cannot run commands. It stops after 10 steps, or when you press Stop. Past runs are listed below. Undo anything from the Workspace Snapshots tab.

## Keyboard shortcuts
Press **Ctrl + /** in the app for the list (Ctrl+1-5 pages, Ctrl+N new chat, Ctrl+B sidebar).

## Settings
Model parameters, threads, context length, API port, thermal/idle options and theme. Lower the context length and thread count on very small machines.
