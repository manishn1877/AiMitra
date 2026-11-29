import { useState } from 'react'
import { invoke } from '@tauri-apps/api/core'
import { FileCode, FolderOpen, Loader2, Play, Save } from 'lucide-react'
import { defaultEntry, projectName, type ProjectFile } from '../lib/projectFiles'

const RUNNABLE = /\.(py|js|mjs|java|go|c|cpp|cc|ps1|html?)$/i

interface ProjectBarProps {
  files: ProjectFile[]
  /** Used for the folder name, for example the chat title. */
  title: string
}

/** Save, open and run the files of one reply. */
export function ProjectBar({ files, title }: ProjectBarProps) {
  const [dir, setDir] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)
  const [message, setMessage] = useState<{ text: string; error: boolean } | null>(null)
  const runnableFiles = files.filter((f) => RUNNABLE.test(f.path))
  const [entry, setEntry] = useState<string>(defaultEntry(files) ?? '')

  const say = (text: string, error = false) => setMessage({ text, error })

  const ensureSaved = async (): Promise<string> => {
    if (dir) return dir
    const saved = await invoke<string>('save_project', {
      name: projectName(title),
      files: files.map((f) => ({ path: f.path, content: f.content })),
    })
    setDir(saved)
    return saved
  }

  const act = async (action: (folder: string) => Promise<string>) => {
    setBusy(true)
    setMessage(null)
    try {
      say(await action(await ensureSaved()))
    } catch (err) {
      say(String(err), true)
    } finally {
      setBusy(false)
    }
  }

  const btn =
    'inline-flex items-center gap-1 rounded border border-slate-300 px-2 py-1 text-xs hover:bg-slate-200 disabled:opacity-50 dark:border-slate-600 dark:hover:bg-slate-700'

  return (
    <div className="mt-3 rounded-lg border border-slate-300 bg-white/60 p-3 text-sm dark:border-slate-600 dark:bg-slate-900/40">
      <div className="mb-2 flex flex-wrap items-center gap-1.5 text-xs text-slate-600 dark:text-slate-300">
        <FileCode className="h-3.5 w-3.5" aria-hidden="true" />
        <span className="font-medium">{files.length} files:</span>
        {files.map((f) => (
          <span key={f.path} className="rounded bg-slate-200 px-1.5 py-0.5 font-mono dark:bg-slate-700">
            {f.path}
          </span>
        ))}
      </div>
      <div className="flex flex-wrap items-center gap-2">
        <button type="button" disabled={busy} className={btn} onClick={() => act(async (d) => `Saved to ${d}`)}>
          <Save className="h-3.5 w-3.5" aria-hidden="true" />
          Save project
        </button>
        <button
          type="button"
          disabled={busy}
          className={btn}
          onClick={() => act((d) => invoke<string>('open_project_in_vscode', { dir: d }))}
        >
          <FolderOpen className="h-3.5 w-3.5" aria-hidden="true" />
          Open in VS Code
        </button>
        {runnableFiles.length > 0 && (
          <>
            {runnableFiles.length > 1 && (
              <select
                value={entry}
                onChange={(e) => setEntry(e.target.value)}
                aria-label="File to run"
                className="rounded border border-slate-300 bg-white px-1 py-1 text-xs dark:border-slate-600 dark:bg-slate-800"
              >
                {runnableFiles.map((f) => (
                  <option key={f.path} value={f.path}>
                    {f.path}
                  </option>
                ))}
              </select>
            )}
            <button
              type="button"
              disabled={busy || !entry}
              className="inline-flex items-center gap-1 rounded bg-green-600 px-2 py-1 text-xs font-medium text-white hover:bg-green-700 disabled:opacity-50"
              onClick={() => act((d) => invoke<string>('run_project', { dir: d, entry }))}
              title="Saves the project, then runs this file in a terminal window (web pages open in your browser)"
            >
              {busy ? <Loader2 className="h-3.5 w-3.5 animate-spin" /> : <Play className="h-3.5 w-3.5" />}
              Run {runnableFiles.length === 1 ? runnableFiles[0].path : ''}
            </button>
          </>
        )}
      </div>
      {message && (
        <p className={message.error ? 'mt-2 text-xs text-red-600 dark:text-red-400' : 'mt-2 break-all text-xs text-slate-600 dark:text-slate-300'}>
          {message.text}
        </p>
      )}
    </div>
  )
}
