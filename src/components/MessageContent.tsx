import { memo, useMemo, useState } from 'react'
import { invoke } from '@tauri-apps/api/core'
import { ExternalLink, Loader2, Play, Terminal } from 'lucide-react'
import { parseMessageParts, runnableLanguage } from '../lib/messageParts'
import { CopyButton } from './CopyButton'
import { riskMessage, scanCode } from '../lib/riskScan'
import { highlight, type TokenKind } from '../lib/highlight'
import { parseMarkdown, type Inline } from '../lib/markdown'

interface RunResult {
  stdout: string
  stderr: string
  exitCode: number | null
  timedOut: boolean
}

const TOKEN_CLASS: Record<TokenKind, string> = {
  plain: '',
  comment: 'text-slate-500 italic',
  string: 'text-emerald-300',
  number: 'text-amber-300',
  keyword: 'text-sky-300',
}

function InlineNodes({ nodes }: { nodes: Inline[] }) {
  return (
    <>
      {nodes.map((n, i) => {
        switch (n.type) {
          case 'text':
            return <span key={i}>{n.text}</span>
          case 'code':
            return (
              <code key={i} className="rounded bg-slate-200 px-1 py-0.5 font-mono text-[0.85em] dark:bg-slate-700">
                {n.text}
              </code>
            )
          case 'strong':
            return (
              <strong key={i}>
                <InlineNodes nodes={n.children} />
              </strong>
            )
          case 'em':
            return (
              <em key={i}>
                <InlineNodes nodes={n.children} />
              </em>
            )
          case 'link':
            // Shown as text with the address visible; opening is the user's choice.
            return (
              <span key={i} className="text-blue-600 underline dark:text-blue-400" title={n.href}>
                {n.text} ({n.href})
              </span>
            )
        }
      })}
    </>
  )
}

function Markdown({ text }: { text: string }) {
  return (
    <>
      {parseMarkdown(text).map((b, i) => {
        switch (b.type) {
          case 'heading':
            return (
              <p key={i} className={`my-2 font-semibold ${b.level <= 2 ? 'text-base' : ''}`}>
                <InlineNodes nodes={b.children} />
              </p>
            )
          case 'paragraph':
            return (
              <p key={i} className="my-2 whitespace-pre-wrap break-words">
                <InlineNodes nodes={b.children} />
              </p>
            )
          case 'list': {
            const Tag = b.ordered ? 'ol' : 'ul'
            return (
              <Tag key={i} className={`my-2 ml-5 ${b.ordered ? 'list-decimal' : 'list-disc'}`}>
                {b.items.map((item, j) => (
                  <li key={j}>
                    <InlineNodes nodes={item} />
                  </li>
                ))}
              </Tag>
            )
          }
          case 'quote':
            return (
              <blockquote key={i} className="my-2 border-l-4 border-slate-400 pl-3 text-slate-600 dark:text-slate-300">
                <InlineNodes nodes={b.children} />
              </blockquote>
            )
          case 'rule':
            return <hr key={i} className="my-3 border-slate-300 dark:border-slate-600" />
        }
      })}
    </>
  )
}

// Ask once per app session, not on every click.
let runWarningAccepted = false

function CodeBlock({ language, code }: { language: string; code: string }) {
  const [running, setRunning] = useState(false)
  const [result, setResult] = useState<RunResult | null>(null)
  const [error, setError] = useState<string | null>(null)
  const [notice, setNotice] = useState<string | null>(null)
  const runnable = runnableLanguage(language) !== null

  /** Asks before running. Risky-looking code is asked about every time, with the reasons. */
  const confirmRun = (): boolean => {
    const { level, findings } = scanCode(code)
    if (level === 'none' && runWarningAccepted) return true
    const base = 'This runs the code on your computer with your own permissions (it is not sandboxed). Only run code you understand.'
    const extra = findings.length ? `\n\n${riskMessage(findings)}` : ''
    const ok = window.confirm(`${base}${extra}\n\nContinue?`)
    if (ok && level !== 'high') runWarningAccepted = true
    return ok
  }

  const run = async () => {
    if (!confirmRun()) return
    setRunning(true)
    setResult(null)
    setError(null)
    try {
      setResult(await invoke<RunResult>('run_code', { language, code }))
    } catch (err) {
      setError(String(err))
    } finally {
      setRunning(false)
    }
  }

  const runInTerminal = async () => {
    if (!confirmRun()) return
    setError(null)
    setNotice(null)
    try {
      setNotice(await invoke<string>('run_in_terminal', { language, code }))
    } catch (err) {
      setError(String(err))
    }
  }

  const openInEditor = async () => {
    setError(null)
    setNotice(null)
    try {
      setNotice(await invoke<string>('open_in_editor', { language, code }))
    } catch (err) {
      setError(String(err))
    }
  }

  const buttonClass =
    'inline-flex items-center gap-1 rounded px-2 py-1 text-xs text-slate-200 hover:bg-slate-700 disabled:opacity-50'

  return (
    <div className="my-3 overflow-hidden rounded-lg border border-slate-700 bg-slate-900 text-left">
      <div className="flex items-center justify-between bg-slate-800 px-3 py-1.5">
        <span className="font-mono text-xs text-slate-300">{language || 'code'}</span>
        <div className="flex items-center gap-1">
          <CopyButton text={code} label="Copy code" className={buttonClass} />
          <button type="button" onClick={openInEditor} className={buttonClass} title="Save and open in VS Code">
            <ExternalLink className="h-3.5 w-3.5" />
            VS Code
          </button>
          {runnable && (
            <button
              type="button"
              onClick={runInTerminal}
              className={buttonClass}
              title="Run in a separate terminal window (works with programs that ask for input)"
            >
              <Terminal className="h-3.5 w-3.5" />
              Terminal
            </button>
          )}
          {runnable && (
            <button
              type="button"
              onClick={run}
              disabled={running}
              className="inline-flex items-center gap-1 rounded bg-green-600 px-2 py-1 text-xs font-medium text-white hover:bg-green-700 disabled:opacity-50"
              title="Run this code on your computer"
            >
              {running ? <Loader2 className="h-3.5 w-3.5 animate-spin" /> : <Play className="h-3.5 w-3.5" />}
              Run
            </button>
          )}
        </div>
      </div>
      <pre className="overflow-x-auto p-3 text-sm leading-relaxed text-slate-100">
        <code>
          {highlight(code, language).map((t, i) =>
            t.kind === 'plain' ? t.text : (
              <span key={i} className={TOKEN_CLASS[t.kind]}>
                {t.text}
              </span>
            ),
          )}
        </code>
      </pre>

      {(result || error || notice) && (
        <div className="border-t border-slate-700 bg-black/40 p-3 font-mono text-xs">
          {notice && <p className="text-slate-300">{notice}</p>}
          {error && <p className="whitespace-pre-wrap text-red-400">{error}</p>}
          {result && (
            <>
              {result.stdout && <pre className="whitespace-pre-wrap text-slate-100">{result.stdout}</pre>}
              {result.stderr && <pre className="whitespace-pre-wrap text-red-400">{result.stderr}</pre>}
              {!result.stdout && !result.stderr && (
                <p className="text-slate-400">(no output)</p>
              )}
              <p className="mt-2 text-slate-400">
                {result.timedOut
                  ? 'Stopped: timed out'
                  : `Finished with exit code ${result.exitCode ?? 'unknown'}`}
              </p>
            </>
          )}
        </div>
      )}
    </div>
  )
}

export const MessageContent = memo(function MessageContent({ content }: { content: string }) {
  // Finished messages are parsed once, not again for every streamed token of a later reply.
  const parts = useMemo(() => parseMessageParts(content), [content])
  return (
    <div className="text-sm leading-relaxed">
      {parts.map((part, i) =>
        part.type === 'code' ? (
          <CodeBlock key={i} language={part.language} code={part.code} />
        ) : (
          <div key={i} className="break-words">
            <Markdown text={part.text} />
          </div>
        ),
      )}
    </div>
  )
})
