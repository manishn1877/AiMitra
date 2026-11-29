export type MessagePart =
  | { type: 'text'; text: string }
  | { type: 'code'; language: string; code: string; closed: boolean; filename?: string }

const FILE_NAME = /^[A-Za-z0-9_][\w./-]*\.[A-Za-z0-9]{1,5}$/

function cleanName(token: string): string | undefined {
  const value = token.replace(/^(?:title|file|filename|name)=/i, '').replace(/^["'`]|["'`]$/g, '')
  return FILE_NAME.test(value) && !value.includes('..') ? value : undefined
}

/** ```html index.html  or  ```python title="app.py" */
function filenameFromInfo(tokens: string[]): string | undefined {
  for (const token of tokens) {
    const name = cleanName(token)
    if (name) return name
  }
  return undefined
}

/** A first line such as  <!-- index.html -->,  // File: Main.java  or  # app.py */
function filenameFromFirstLine(code: string): string | undefined {
  const first = code.split('\n', 1)[0]
  const match = /^\s*(?:\/\/|#|<!--|\/\*)\s*(?:file(?:name)?:\s*)?(\S+?)\s*(?:-->|\*\/)?\s*$/i.exec(first)
  return match ? cleanName(match[1]) : undefined
}

function lastLine(text: string): string {
  const lines = text.split('\n').map((l) => l.trim()).filter(Boolean)
  return lines[lines.length - 1] ?? ''
}

/** A line right before the code block such as  **index.html**,  `app.py`  or  ### style.css: */
function filenameFromLine(line: string): string | undefined {
  const match = /^(?:#+\s*|\*\*|`|File:\s*)?(\S+?)(?:\*\*|`)?:?$/i.exec(line)
  return match ? cleanName(match[1]) : undefined
}

/**
 * Splits a model reply into plain text and fenced code blocks (```lang ... ```).
 * An unterminated fence (reply still incomplete, or cut off) is returned as a
 * code block with `closed: false` so the code is still usable.
 */
export function parseMessageParts(content: string): MessagePart[] {
  const parts: MessagePart[] = []
  const fence = /```([^\n`]*)\n([\s\S]*?)(```|$)/g
  let last = 0
  let match: RegExpExecArray | null

  while ((match = fence.exec(content)) !== null) {
    if (match.index > last) {
      parts.push({ type: 'text', text: content.slice(last, match.index) })
    }
    const info = match[1].trim().split(/\s+/)
    const code = match[2].replace(/\n$/, '')
    const filename = filenameFromInfo(info.slice(1)) ?? filenameFromFirstLine(code) ?? filenameFromLine(lastLine(content.slice(last, match.index)))
    parts.push({
      type: 'code',
      language: info[0].toLowerCase(),
      code,
      closed: match[3] === '```',
      ...(filename ? { filename } : {}),
    })
    last = match.index + match[0].length
  }

  if (last < content.length) {
    parts.push({ type: 'text', text: content.slice(last) })
  }
  return parts
}

/** Languages the desktop app can execute. Keep in sync with normalize_language in main.rs. */
export function runnableLanguage(language: string): 'python' | 'javascript' | null {
  switch (language.trim().toLowerCase()) {
    case 'python':
    case 'py':
    case 'python3':
      return 'python'
    case 'javascript':
    case 'js':
    case 'node':
    case 'mjs':
      return 'javascript'
    default:
      return null
  }
}
