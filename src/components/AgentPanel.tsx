import { useEffect, useRef, useState } from 'react'
import { invoke } from '@tauri-apps/api/core'
import { Bot, Check, Square, X } from 'lucide-react'
import { useChat } from '../hooks/useChat'
import {
  MAX_STEPS,
  MAX_WRITES,
  MAX_INVALID_IN_A_ROW,
  buildAgentPrompt,
  describeAction,
  isStuck,
  parseAction,
  truncateObservation,
  type AgentAction,
  type AgentStatus,
  type AgentStep,
} from '../lib/agent'
import { useAgentStore } from '../lib/agentStore'
import { cn } from '../lib/utils'
import type { WsEntry } from '../lib/workspaceTools'

interface ProjectEntry {
  name: string
  path: string
}
interface DiffLine {
  kind: 'same' | 'add' | 'del' | 'skip'
  text: string
  oldNo: number | null
  newNo: number | null
}
interface Pending {
  path: string
  lines: DiffLine[]
  decide: (approved: boolean) => void
}

const LINE_CLASS: Record<DiffLine['kind'], string> = {
  same: '',
  add: 'bg-green-500/15 text-green-700 dark:text-green-300',
  del: 'bg-red-500/15 text-red-700 dark:text-red-300',
  skip: 'text-slate-400 italic',
}

export function AgentPanel({ modelReady }: { modelReady: boolean }) {
  const { send, stop, isGenerating, streamingText, error } = useChat()
  const runs = useAgentStore((s) => s.runs)
  const store = useAgentStore.getState
  const [projects, setProjects] = useState<ProjectEntry[]>([])
  const [dir, setDir] = useState('')
  const [goal, setGoal] = useState('')
  const [status, setStatus] = useState<AgentStatus>('idle')
  const [currentId, setCurrentId] = useState<string | null>(null)
  const [pending, setPending] = useState<Pending | null>(null)
  const stopRef = useRef(false)
  const pendingRef = useRef<Pending | null>(null)

  useEffect(() => {
    invoke<ProjectEntry[]>('ws_list_projects')
      .then((list) => {
        setProjects(list)
        setDir((d) => d || list[0]?.path || '')
      })
      .catch(() => setProjects([]))
  }, [])

  const busy = status === 'running' || status === 'waiting'
  const current = runs.find((r) => r.id === currentId) ?? null

  const execute = async (id: string, action: AgentAction, writes: { count: number }): Promise<string> => {
    const log = (line: string) => store().addLog(id, line)
    try {
      if (action.tool === 'list_dir') {
        const entries = await invoke<WsEntry[]>('ws_list_dir', { dir, rel: action.path })
        log(`Listed ${action.path || '.'}`)
        if (entries.length === 0) return '(empty folder)'
        return entries
          .slice(0, 100)
          .map((e) => (e.isDir ? `${e.name}/` : `${e.name} (${e.size} bytes)`))
          .join('\n')
      }
      if (action.tool === 'read_file') {
        const text = await invoke<string>('ws_read_file', { dir, rel: action.path })
        log(`Read ${action.path}`)
        return text || '(empty file)'
      }
      if (action.tool === 'write_file') {
        if (writes.count >= MAX_WRITES) return `Refused: the limit of ${MAX_WRITES} file changes per run was reached.`
        const lines = await invoke<DiffLine[]>('ws_preview_write', { dir, rel: action.path, content: action.content })
        setStatus('waiting')
        const approved = await new Promise<boolean>((resolve) => {
          const p: Pending = { path: action.path, lines, decide: resolve }
          pendingRef.current = p
          setPending(p)
        })
        pendingRef.current = null
        setPending(null)
        setStatus('running')
        if (!approved) {
          log(`Rejected change to ${action.path}`)
          return 'The user rejected this change. Do not repeat it; try something different or finish.'
        }
        await invoke('ws_write_file', { dir, rel: action.path, content: action.content })
        writes.count += 1
        log(`Wrote ${action.path} (approved)`)
        return `Saved ${action.path}.`
      }
    } catch (err) {
      log(`Error: ${String(err)}`)
      return `Error: ${String(err)}`
    }
    return ''
  }

  const run = async () => {
    if (busy || !dir || !goal.trim()) return
    const id = `run-${Date.now()}`
    stopRef.current = false
    setCurrentId(id)
    setStatus('running')
    store().start({ id, goal: goal.trim(), project: dir, startedAt: Date.now(), status: 'running', summary: '', log: [] })
    const finish = (s: AgentStatus, summary: string) => {
      setStatus(s)
      store().update(id, { status: s, summary })
    }

    const steps: AgentStep[] = []
    const writes = { count: 0 }
    let invalid = 0
    let note: string | undefined
    for (let n = 0; n < MAX_STEPS; n++) {
      if (stopRef.current) return finish('stopped', 'Stopped by you.')
      const reply = await send([{ role: 'user', content: buildAgentPrompt(goal, steps, note) }])
      if (!reply) return finish('failed', 'The model did not answer. Is a model loaded?')
      if (stopRef.current || reply.stopped) return finish('stopped', 'Stopped by you.')
      note = undefined

      const parsed = parseAction(reply.text)
      if (!parsed.ok) {
        invalid += 1
        store().addLog(id, `Unusable reply: ${parsed.error}`)
        if (invalid > MAX_INVALID_IN_A_ROW) return finish('failed', 'The model kept replying in the wrong format.')
        note = parsed.error
        continue
      }
      invalid = 0
      const action = parsed.action
      if (action.tool === 'finish') {
        store().addLog(id, 'Finished')
        return finish('finished', action.summary)
      }
      store().addLog(id, describeAction(action))
      const result = await execute(id, action, writes)
      if (stopRef.current) return finish('stopped', 'Stopped by you.')
      steps.push({ action, result: truncateObservation(result) })
      if (isStuck(steps)) return finish('failed', 'The model repeated the same step. Stopped to avoid a loop.')
    }
    finish('stopped', `Reached the limit of ${MAX_STEPS} steps. Review the changes, then run again if needed.`)
  }

  const requestStop = () => {
    stopRef.current = true
    pendingRef.current?.decide(false)
    stop()
  }

  return (
    <div className="flex min-h-0 flex-1 flex-col overflow-y-auto p-6">
      <div className="mx-auto w-full max-w-3xl">
        <h2 className="flex items-center gap-2 text-2xl font-semibold text-slate-900 dark:text-slate-100">
          <Bot className="h-6 w-6" /> Agent
        </h2>
        <p className="mt-1 text-sm text-slate-600 dark:text-slate-400">
          Give the model a goal for one project. It can look at files and propose changes; <strong>every change waits for your approval</strong>.
          It cannot run commands or leave the project folder, and it stops after {MAX_STEPS} steps. A snapshot is taken before edits, so you can undo from the Workspace tab.
        </p>

        {projects.length === 0 ? (
          <p className="mt-4 text-sm text-slate-500">No projects yet. Save a project from Chat first.</p>
        ) : (
          <div className="mt-4 space-y-3">
            <select
              value={dir}
              disabled={busy}
              onChange={(e) => setDir(e.target.value)}
              className="w-full rounded border border-slate-300 bg-transparent px-2 py-1.5 text-sm dark:border-slate-600"
              aria-label="Project"
            >
              {projects.map((p) => (
                <option key={p.path} value={p.path}>
                  {p.name}
                </option>
              ))}
            </select>
            <textarea
              value={goal}
              disabled={busy}
              onChange={(e) => setGoal(e.target.value)}
              rows={3}
              placeholder="What should the agent do? e.g. “Add a dark mode toggle to index.html”"
              className="w-full rounded border border-slate-300 bg-transparent p-2 text-sm dark:border-slate-600"
            />
            <div className="flex items-center gap-2">
              {busy ? (
                <button type="button" onClick={requestStop} className="inline-flex items-center gap-1 rounded bg-red-600 px-3 py-1.5 text-sm text-white">
                  <Square className="h-4 w-4" /> Stop
                </button>
              ) : (
                <button
                  type="button"
                  onClick={() => void run()}
                  disabled={!goal.trim() || !modelReady}
                  className="rounded bg-brand-600 px-3 py-1.5 text-sm font-medium text-white disabled:opacity-40"
                >
                  Run agent
                </button>
              )}
              {!modelReady && <span className="text-xs text-amber-600">Load a model first (Models tab).</span>}
              {isGenerating && <span className="text-xs text-slate-500">Model is thinking… ({streamingText.length} chars)</span>}
            </div>
            {error && <p className="text-sm text-red-500">{error}</p>}
          </div>
        )}

        {pending && (
          <div className="mt-4 rounded-lg border-2 border-amber-400 p-3">
            <p className="mb-2 text-sm font-medium">The agent wants to change <code>{pending.path}</code></p>
            <div className="max-h-72 overflow-auto rounded border border-slate-200 font-mono text-xs dark:border-slate-700">
              {pending.lines.length === 0 && <p className="p-2 text-slate-500">No difference from the current file.</p>}
              {pending.lines.map((l, i) => (
                <div key={i} className={cn('flex whitespace-pre', LINE_CLASS[l.kind])}>
                  <span className="w-4 shrink-0 select-none text-center">{l.kind === 'add' ? '+' : l.kind === 'del' ? '−' : ''}</span>
                  <span>{l.text}</span>
                </div>
              ))}
            </div>
            <div className="mt-2 flex gap-2">
              <button type="button" onClick={() => pending.decide(true)} className="inline-flex items-center gap-1 rounded bg-green-600 px-3 py-1 text-sm text-white">
                <Check className="h-4 w-4" /> Approve change
              </button>
              <button type="button" onClick={() => pending.decide(false)} className="inline-flex items-center gap-1 rounded bg-slate-500 px-3 py-1 text-sm text-white">
                <X className="h-4 w-4" /> Reject
              </button>
            </div>
          </div>
        )}

        {current && (
          <div className="mt-4 rounded-lg border border-slate-200 p-3 text-sm dark:border-slate-700">
            <p className="font-medium">
              Current run <span className="ml-2 text-xs text-slate-500">({status})</span>
            </p>
            <ol className="mt-1 list-decimal pl-5 text-slate-600 dark:text-slate-300">
              {current.log.map((l, i) => (
                <li key={i}>{l}</li>
              ))}
            </ol>
            {current.summary && <p className="mt-2">{current.summary}</p>}
          </div>
        )}

        {runs.length > 0 && (
          <div className="mt-6">
            <div className="flex items-center justify-between">
              <h3 className="text-sm font-semibold">Past runs</h3>
              <button type="button" className="text-xs text-slate-500 underline disabled:opacity-40" disabled={busy} onClick={() => store().clear()}>
                Clear history
              </button>
            </div>
            {runs.map((r) => (
              <details key={r.id} className="mt-1 rounded border border-slate-200 p-2 text-sm dark:border-slate-700">
                <summary className="cursor-pointer truncate">
                  {r.goal} <span className="text-xs text-slate-400">· {r.status} · {new Date(r.startedAt).toLocaleString()}</span>
                </summary>
                <ol className="mt-1 list-decimal pl-5 text-xs text-slate-500">
                  {r.log.map((l, i) => (
                    <li key={i}>{l}</li>
                  ))}
                </ol>
                {r.summary && <p className="mt-1 text-xs">{r.summary}</p>}
              </details>
            ))}
          </div>
        )}
      </div>
    </div>
  )
}
