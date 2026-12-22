import { useCallback, useEffect, useRef, useState, type ReactNode } from 'react'
import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import {
  ChevronDown,
  ChevronRight,
  ExternalLink,
  File as FileIcon,
  FilePlus,
  Folder,
  FolderPlus,
  GitBranch,
  History,
  Pencil,
  Play,
  RefreshCw,
  Save,
  Square,
  Trash2,
} from 'lucide-react'
import {
  appendLog,
  formatSize,
  formatWhen,
  gitStateLabel,
  joinPath,
  nameProblem,
  parentPath,
  type GitFile,
  type WsEntry,
} from '../lib/workspaceTools'
import { cn } from '../lib/utils'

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
interface GitStatus {
  available: boolean
  isRepo: boolean
  branch: string
  files: GitFile[]
}
interface Snapshot {
  id: string
  label: string
  createdMs: number
  files: number
}
interface SnapshotChange {
  path: string
  kind: string
}
interface OpenFile {
  path: string
  content: string
  saved: string
}
interface DiffView {
  path: string
  against: string
  title: string
  lines: DiffLine[]
}

type Tab = 'files' | 'git' | 'snapshots'

const LINE_CLASS: Record<DiffLine['kind'], string> = {
  same: '',
  add: 'bg-green-500/15 text-green-700 dark:text-green-300',
  del: 'bg-red-500/15 text-red-700 dark:text-red-300',
  skip: 'text-slate-400 italic',
}

export function WorkspacePanel() {
  const [projects, setProjects] = useState<ProjectEntry[]>([])
  const [dir, setDir] = useState('')
  const [tab, setTab] = useState<Tab>('files')
  const [tree, setTree] = useState<Record<string, WsEntry[]>>({})
  const [expanded, setExpanded] = useState<Set<string>>(new Set(['']))
  const [selected, setSelected] = useState<string | null>(null)
  const [file, setFile] = useState<OpenFile | null>(null)
  const [diff, setDiff] = useState<DiffView | null>(null)
  const [git, setGit] = useState<GitStatus | null>(null)
  const [commitMessage, setCommitMessage] = useState('')
  const [snapshots, setSnapshots] = useState<Snapshot[]>([])
  const [changes, setChanges] = useState<{ id: string; items: SnapshotChange[] } | null>(null)
  const [notice, setNotice] = useState<string | null>(null)
  const [error, setError] = useState<string | null>(null)
  const [devRunning, setDevRunning] = useState(false)
  const [devUrl, setDevUrl] = useState<string | null>(null)
  const [devLog, setDevLog] = useState<string[]>([])
  const [installDeps, setInstallDeps] = useState(false)
  const logRef = useRef<HTMLPreElement>(null)
  const gutterRef = useRef<HTMLPreElement>(null)

  const dirty = !!file && file.content !== file.saved
  const fail = (err: unknown) => {
    setNotice(null)
    setError(String(err))
  }
  const ok = (message: string) => {
    setError(null)
    setNotice(message)
  }

  const loadProjects = useCallback(async () => {
    try {
      const list = await invoke<ProjectEntry[]>('ws_list_projects')
      setProjects(list)
      setDir((current) => current || list[0]?.path || '')
    } catch (err) {
      fail(err)
    }
  }, [])

  const loadDir = useCallback(
    async (rel: string, project = dir) => {
      if (!project) return
      try {
        const entries = await invoke<WsEntry[]>('ws_list_dir', { dir: project, rel })
        setTree((t) => ({ ...t, [rel]: entries }))
      } catch (err) {
        fail(err)
      }
    },
    [dir],
  )

  const loadGit = useCallback(async () => {
    if (!dir) return
    try {
      setGit(await invoke<GitStatus>('ws_git_status', { dir }))
    } catch (err) {
      fail(err)
    }
  }, [dir])

  const loadSnapshots = useCallback(async () => {
    if (!dir) return
    try {
      setSnapshots(await invoke<Snapshot[]>('ws_snapshot_list', { dir }))
    } catch (err) {
      fail(err)
    }
  }, [dir])

  useEffect(() => {
    void loadProjects()
  }, [loadProjects])

  // Switching project resets everything that belonged to the previous one.
  useEffect(() => {
    setTree({})
    setExpanded(new Set(['']))
    setFile(null)
    setDiff(null)
    setSelected(null)
    setGit(null)
    setSnapshots([])
    setChanges(null)
    if (dir) {
      void loadDir('', dir)
      void loadGit()
      void loadSnapshots()
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [dir])

  useEffect(() => {
    let unlisten: Array<() => void> = []
    let cancelled = false
    void (async () => {
      const subs = await Promise.all([
        listen<{ line: string }>('devserver:log', (e) => setDevLog((l) => appendLog(l, e.payload.line))),
        listen<{ url: string }>('devserver:url', (e) => setDevUrl(e.payload.url)),
        listen('devserver:exit', () => {
          setDevRunning(false)
          setDevLog((l) => appendLog(l, '— server stopped —'))
        }),
      ])
      if (cancelled) subs.forEach((u) => u())
      else unlisten = subs
    })()
    invoke<{ running: boolean }>('ws_dev_status')
      .then((s) => setDevRunning(s.running))
      .catch(() => undefined)
    return () => {
      cancelled = true
      unlisten.forEach((u) => u())
    }
  }, [])

  useEffect(() => {
    if (logRef.current) logRef.current.scrollTop = logRef.current.scrollHeight
  }, [devLog])

  const confirmDiscard = () => !dirty || window.confirm('You have unsaved changes. Discard them?')

  const toggle = async (entry: WsEntry) => {
    setSelected(entry.path)
    if (entry.isDir) {
      const next = new Set(expanded)
      if (next.has(entry.path)) next.delete(entry.path)
      else {
        next.add(entry.path)
        if (!tree[entry.path]) await loadDir(entry.path)
      }
      setExpanded(next)
      return
    }
    if (!confirmDiscard()) return
    try {
      const content = await invoke<string>('ws_read_file', { dir, rel: entry.path })
      setFile({ path: entry.path, content, saved: content })
      setDiff(null)
      setError(null)
    } catch (err) {
      fail(err)
    }
  }

  const save = useCallback(async () => {
    if (!file || !dir) return
    try {
      await invoke('ws_write_file', { dir, rel: file.path, content: file.content })
      setFile({ ...file, saved: file.content })
      ok(`Saved ${file.path}`)
      void loadGit()
      void loadSnapshots()
    } catch (err) {
      fail(err)
    }
  }, [file, dir, loadGit, loadSnapshots])

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 's' && file) {
        e.preventDefault()
        void save()
      }
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [file, save])

  const refreshAll = async () => {
    const open = [...expanded]
    await Promise.all(open.map((rel) => loadDir(rel)))
    void loadGit()
    void loadSnapshots()
  }

  const create = async (kind: 'file' | 'dir') => {
    const base = selected && tree[selected] ? selected : parentPath(selected ?? '')
    const name = window.prompt(kind === 'file' ? 'New file name' : 'New folder name', '')
    if (name === null) return
    const problem = nameProblem(name)
    if (problem) return fail(problem)
    const rel = joinPath(base, name.trim())
    try {
      await invoke(kind === 'file' ? 'ws_create_file' : 'ws_create_dir', { dir, rel })
      setExpanded((s) => new Set(s).add(base))
      await loadDir(base)
      void loadGit()
      ok(`Created ${rel}`)
    } catch (err) {
      fail(err)
    }
  }

  const rename = async () => {
    if (!selected) return
    const name = window.prompt('New name', selected.split('/').pop() ?? '')
    if (name === null) return
    const problem = nameProblem(name)
    if (problem) return fail(problem)
    const to = joinPath(parentPath(selected), name.trim())
    try {
      await invoke('ws_rename', { dir, from: selected, to })
      if (file && (file.path === selected || file.path.startsWith(`${selected}/`))) setFile(null)
      setSelected(to)
      await loadDir(parentPath(selected))
      void loadGit()
      ok(`Renamed to ${to}`)
    } catch (err) {
      fail(err)
    }
  }

  const trash = async () => {
    if (!selected) return
    if (!window.confirm(`Move "${selected}" to the project's trash folder? You can still get it back from .aimitra/trash.`)) return
    try {
      await invoke('ws_trash', { dir, rel: selected })
      if (file && (file.path === selected || file.path.startsWith(`${selected}/`))) setFile(null)
      setSelected(null)
      await loadDir(parentPath(selected))
      void loadGit()
      ok('Moved to the trash folder.')
    } catch (err) {
      fail(err)
    }
  }

  const showDiff = async (path: string, against: string, title: string) => {
    try {
      const lines = await invoke<DiffLine[]>('ws_diff', { dir, rel: path, against })
      setDiff({ path, against, title, lines })
    } catch (err) {
      fail(err)
    }
  }

  const commit = async () => {
    try {
      const line = await invoke<string>('ws_git_commit', { dir, message: commitMessage })
      setCommitMessage('')
      ok(line)
      void loadGit()
    } catch (err) {
      fail(err)
    }
  }

  const takeSnapshot = async () => {
    const label = window.prompt('Name this snapshot', '')
    if (label === null) return
    try {
      await invoke('ws_snapshot_create', { dir, label })
      ok('Snapshot saved.')
      void loadSnapshots()
    } catch (err) {
      fail(err)
    }
  }

  const restoreSnapshot = async (snap: Snapshot) => {
    if (dirty && !confirmDiscard()) return
    if (
      !window.confirm(
        `Restore "${snap.label}"? Files from the snapshot overwrite the current ones. A safety snapshot of the current state is taken first, and files created since are kept.`,
      )
    )
      return
    try {
      const n = await invoke<number>('ws_snapshot_restore', { dir, id: snap.id })
      setFile(null)
      ok(`Restored ${n} files.`)
      await refreshAll()
    } catch (err) {
      fail(err)
    }
  }

  const startDev = async () => {
    setDevLog([])
    setDevUrl(null)
    try {
      await invoke<string>('ws_dev_start', { dir, install: installDeps })
      setDevRunning(true)
    } catch (err) {
      fail(err)
    }
  }

  const renderTree = (rel: string, depth: number): ReactNode =>
    (tree[rel] ?? []).map((entry) => (
      <div key={entry.path}>
        <button
          type="button"
          onClick={() => void toggle(entry)}
          className={cn(
            'flex w-full items-center gap-1 rounded px-1 py-0.5 text-left text-sm hover:bg-slate-100 dark:hover:bg-slate-800',
            selected === entry.path && 'bg-brand-50 dark:bg-brand-900/30',
          )}
          style={{ paddingLeft: depth * 12 + 4 }}
          title={entry.isDir ? entry.path : `${entry.path} (${formatSize(entry.size)})`}
        >
          {entry.isDir ? (
            expanded.has(entry.path) ? <ChevronDown className="h-3.5 w-3.5" /> : <ChevronRight className="h-3.5 w-3.5" />
          ) : (
            <span className="w-3.5" />
          )}
          {entry.isDir ? <Folder className="h-4 w-4 text-amber-500" /> : <FileIcon className="h-4 w-4 text-slate-400" />}
          <span className="truncate">{entry.name}</span>
        </button>
        {entry.isDir && expanded.has(entry.path) && renderTree(entry.path, depth + 1)}
      </div>
    ))

  const tabButton = (id: Tab, label: string, icon: ReactNode, onOpen?: () => void) => (
    <button
      type="button"
      onClick={() => {
        setTab(id)
        onOpen?.()
      }}
      className={cn(
        'flex flex-1 items-center justify-center gap-1 px-2 py-1.5 text-xs font-medium',
        tab === id ? 'border-b-2 border-brand-500 text-brand-700 dark:text-brand-300' : 'text-slate-500',
      )}
    >
      {icon}
      {label}
    </button>
  )

  if (projects.length === 0) {
    return (
      <div className="flex flex-1 items-center justify-center p-8 text-center text-sm text-slate-500">
        <div>
          <p className="font-medium text-slate-700 dark:text-slate-200">No projects yet</p>
          <p className="mt-1">Ask the AI for a multi-file project in Chat and press “Save project”. It will appear here.</p>
          {error && <p className="mt-2 text-red-500">{error}</p>}
          <button type="button" className="btn-ghost mt-3" onClick={() => void loadProjects()}>
            Check again
          </button>
        </div>
      </div>
    )
  }

  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <div className="flex items-center gap-2 border-b border-slate-200 px-3 py-2 dark:border-slate-700">
        <select
          value={dir}
          onChange={(e) => confirmDiscard() && setDir(e.target.value)}
          className="max-w-xs flex-1 rounded border border-slate-300 bg-transparent px-2 py-1 text-sm dark:border-slate-600"
          aria-label="Project"
        >
          {projects.map((p) => (
            <option key={p.path} value={p.path}>
              {p.name}
            </option>
          ))}
        </select>
        <button type="button" className="btn-ghost p-1.5" title="Refresh" onClick={() => void refreshAll()}>
          <RefreshCw className="h-4 w-4" />
        </button>
        <button
          type="button"
          className="btn-ghost p-1.5 text-xs"
          title="Open this project in VS Code"
          onClick={() => invoke<string>('open_project_in_vscode', { dir }).then(ok, fail)}
        >
          <ExternalLink className="h-4 w-4" />
        </button>
        <div className="ml-auto flex items-center gap-2">
          {devUrl && (
            <button
              type="button"
              className="text-xs text-blue-600 underline dark:text-blue-400"
              onClick={() => invoke('ws_open_url', { url: devUrl }).catch(fail)}
              title="Open in your browser"
            >
              {devUrl}
            </button>
          )}
          <label className="flex items-center gap-1 text-xs text-slate-500" title="Runs npm install first (downloads packages from the internet)">
            <input type="checkbox" checked={installDeps} onChange={(e) => setInstallDeps(e.target.checked)} disabled={devRunning} />
            npm install
          </label>
          {devRunning ? (
            <button type="button" className="inline-flex items-center gap-1 rounded bg-red-600 px-2 py-1 text-xs text-white" onClick={() => void invoke('ws_dev_stop')}>
              <Square className="h-3.5 w-3.5" /> Stop server
            </button>
          ) : (
            <button type="button" className="inline-flex items-center gap-1 rounded bg-green-600 px-2 py-1 text-xs text-white" onClick={() => void startDev()}>
              <Play className="h-3.5 w-3.5" /> Start server
            </button>
          )}
        </div>
      </div>

      <div className="flex min-h-0 flex-1">
        <aside className="flex w-64 flex-col border-r border-slate-200 dark:border-slate-700">
          <div className="flex border-b border-slate-200 dark:border-slate-700">
            {tabButton('files', 'Files', <Folder className="h-3.5 w-3.5" />)}
            {tabButton('git', 'Git', <GitBranch className="h-3.5 w-3.5" />, () => void loadGit())}
            {tabButton('snapshots', 'Snapshots', <History className="h-3.5 w-3.5" />, () => void loadSnapshots())}
          </div>

          {tab === 'files' && (
            <>
              <div className="flex gap-1 border-b border-slate-200 p-1 dark:border-slate-700">
                <button type="button" className="btn-ghost p-1.5" title="New file" onClick={() => void create('file')}>
                  <FilePlus className="h-4 w-4" />
                </button>
                <button type="button" className="btn-ghost p-1.5" title="New folder" onClick={() => void create('dir')}>
                  <FolderPlus className="h-4 w-4" />
                </button>
                <button type="button" className="btn-ghost p-1.5 disabled:opacity-40" title="Rename" disabled={!selected} onClick={() => void rename()}>
                  <Pencil className="h-4 w-4" />
                </button>
                <button type="button" className="btn-ghost p-1.5 disabled:opacity-40" title="Move to trash" disabled={!selected} onClick={() => void trash()}>
                  <Trash2 className="h-4 w-4" />
                </button>
              </div>
              <div className="flex-1 overflow-y-auto p-1">{renderTree('', 0)}</div>
            </>
          )}

          {tab === 'git' && (
            <div className="flex-1 overflow-y-auto p-2 text-sm">
              {git && !git.available && <p className="text-slate-500">Git is not installed. Install it from git-scm.com to use this tab.</p>}
              {git && git.available && !git.isRepo && (
                <div>
                  <p className="text-slate-500">This project is not a Git repository yet.</p>
                  <button
                    type="button"
                    className="btn-ghost mt-2"
                    onClick={() => invoke('ws_git_init', { dir }).then(() => loadGit(), fail)}
                  >
                    Start version control
                  </button>
                </div>
              )}
              {git?.isRepo && (
                <>
                  <p className="mb-2 flex items-center gap-1 text-xs text-slate-500">
                    <GitBranch className="h-3.5 w-3.5" /> {git.branch}
                  </p>
                  {git.files.length === 0 && <p className="text-slate-500">No changes.</p>}
                  {git.files.map((f) => (
                    <button
                      key={f.path}
                      type="button"
                      onClick={() => void showDiff(f.path, 'head', `${f.path} vs last commit`)}
                      className="flex w-full items-center justify-between gap-2 rounded px-1 py-0.5 text-left hover:bg-slate-100 dark:hover:bg-slate-800"
                    >
                      <span className="truncate">{f.path}</span>
                      <span className="text-xs text-slate-400">{gitStateLabel(f)}</span>
                    </button>
                  ))}
                  <textarea
                    value={commitMessage}
                    onChange={(e) => setCommitMessage(e.target.value)}
                    placeholder="Commit message"
                    rows={2}
                    className="mt-3 w-full rounded border border-slate-300 bg-transparent p-1 text-sm dark:border-slate-600"
                  />
                  <button
                    type="button"
                    disabled={!commitMessage.trim() || git.files.length === 0}
                    onClick={() => void commit()}
                    className="mt-1 w-full rounded bg-brand-600 px-2 py-1 text-xs font-medium text-white disabled:opacity-40"
                  >
                    Commit all changes
                  </button>
                  <p className="mt-1 text-[11px] text-slate-400">Commits stay on your computer. AiMitra never pushes.</p>
                </>
              )}
            </div>
          )}

          {tab === 'snapshots' && (
            <div className="flex-1 overflow-y-auto p-2 text-sm">
              <button type="button" className="btn-ghost mb-2 w-full" onClick={() => void takeSnapshot()}>
                Take a snapshot now
              </button>
              {snapshots.length === 0 && <p className="text-slate-500">No snapshots yet. One is taken automatically before edits.</p>}
              {snapshots.map((s) => (
                <div key={s.id} className="mb-2 rounded border border-slate-200 p-2 dark:border-slate-700">
                  <p className="truncate font-medium" title={s.label}>{s.label}</p>
                  <p className="text-xs text-slate-400">
                    {formatWhen(s.createdMs)} · {s.files} files
                  </p>
                  <div className="mt-1 flex gap-1">
                    <button
                      type="button"
                      className="btn-ghost px-1.5 py-0.5 text-xs"
                      onClick={() =>
                        invoke<SnapshotChange[]>('ws_snapshot_changes', { dir, id: s.id }).then(
                          (items) => setChanges({ id: s.id, items }),
                          fail,
                        )
                      }
                    >
                      Compare
                    </button>
                    <button type="button" className="btn-ghost px-1.5 py-0.5 text-xs" onClick={() => void restoreSnapshot(s)}>
                      Restore
                    </button>
                  </div>
                  {changes?.id === s.id && (
                    <div className="mt-1 text-xs">
                      {changes.items.length === 0 && <p className="text-slate-500">Identical to now.</p>}
                      {changes.items.map((c) => (
                        <button
                          key={c.path}
                          type="button"
                          className="flex w-full justify-between gap-2 text-left hover:underline"
                          onClick={() => void showDiff(c.path, s.id, `${c.path} vs “${s.label}”`)}
                        >
                          <span className="truncate">{c.path}</span>
                          <span className="text-slate-400">{c.kind}</span>
                        </button>
                      ))}
                    </div>
                  )}
                </div>
              ))}
            </div>
          )}
        </aside>

        <section className="flex min-w-0 flex-1 flex-col">
          {diff ? (
            <>
              <div className="flex items-center justify-between border-b border-slate-200 px-3 py-1.5 text-sm dark:border-slate-700">
                <span className="truncate font-medium">{diff.title}</span>
                <button type="button" className="btn-ghost px-2 py-0.5 text-xs" onClick={() => setDiff(null)}>
                  Close diff
                </button>
              </div>
              <div className="flex-1 overflow-auto font-mono text-xs">
                {diff.lines.length === 0 && <p className="p-3 text-slate-500">No differences.</p>}
                {diff.lines.map((l, i) => (
                  <div key={i} className={cn('flex whitespace-pre', LINE_CLASS[l.kind])}>
                    <span className="w-10 shrink-0 select-none px-1 text-right text-slate-400">{l.oldNo ?? ''}</span>
                    <span className="w-10 shrink-0 select-none px-1 text-right text-slate-400">{l.newNo ?? ''}</span>
                    <span className="w-4 shrink-0 select-none text-center">{l.kind === 'add' ? '+' : l.kind === 'del' ? '−' : ''}</span>
                    <span>{l.text}</span>
                  </div>
                ))}
              </div>
            </>
          ) : file ? (
            <>
              <div className="flex items-center justify-between border-b border-slate-200 px-3 py-1.5 text-sm dark:border-slate-700">
                <span className="truncate font-medium">
                  {file.path}
                  {dirty && <span className="ml-1 text-amber-500" title="Unsaved changes">●</span>}
                </span>
                <div className="flex gap-1">
                  <button
                    type="button"
                    className="btn-ghost px-2 py-0.5 text-xs"
                    disabled={dirty}
                    title={dirty ? 'Save first to compare' : 'Compare with the last Git commit'}
                    onClick={() => void showDiff(file.path, 'head', `${file.path} vs last commit`)}
                  >
                    Diff
                  </button>
                  <button
                    type="button"
                    className="inline-flex items-center gap-1 rounded bg-brand-600 px-2 py-0.5 text-xs text-white disabled:opacity-40"
                    disabled={!dirty}
                    onClick={() => void save()}
                    title="Save (Ctrl+S)"
                  >
                    <Save className="h-3.5 w-3.5" /> Save
                  </button>
                </div>
              </div>
              <div className="flex min-h-0 flex-1">
              <pre
                ref={gutterRef}
                aria-hidden
                className="select-none overflow-hidden bg-slate-50 py-3 pl-2 pr-2 text-right font-mono text-sm leading-relaxed text-slate-400 dark:bg-slate-900/50"
              >
                {Array.from({ length: Math.min(file.content.split('\n').length, 20000) }, (_, i) => i + 1).join('\n')}
              </pre>
              <textarea
                value={file.content}
                onScroll={(e) => {
                  if (gutterRef.current) gutterRef.current.scrollTop = e.currentTarget.scrollTop
                }}
                onChange={(e) => setFile({ ...file, content: e.target.value })}
                spellCheck={false}
                wrap="off"
                onKeyDown={(e) => {
                  if (e.key === 'Tab' && !e.shiftKey) {
                    e.preventDefault()
                    const el = e.currentTarget
                    const { selectionStart: a, selectionEnd: b } = el
                    const next = `${file.content.slice(0, a)}  ${file.content.slice(b)}`
                    setFile({ ...file, content: next })
                    requestAnimationFrame(() => el.setSelectionRange(a + 2, a + 2))
                  }
                }}
                className="flex-1 resize-none bg-transparent p-3 font-mono text-sm leading-relaxed outline-none"
                aria-label={`Editing ${file.path}`}
              />
              </div>
            </>
          ) : (
            <div className="flex flex-1 items-center justify-center text-sm text-slate-500">Select a file to edit it.</div>
          )}

          {(devRunning || devLog.length > 0) && (
            <pre ref={logRef} className="h-32 overflow-auto border-t border-slate-200 bg-black/80 p-2 font-mono text-xs text-slate-200 dark:border-slate-700">
              {devLog.join('\n')}
            </pre>
          )}
          {(notice || error) && (
            <div className={cn('border-t px-3 py-1 text-xs', error ? 'border-red-300 text-red-600' : 'border-slate-200 text-slate-500 dark:border-slate-700')}>
              {error ?? notice}
            </div>
          )}
        </section>
      </div>
    </div>
  )
}
