import { FolderOpen, Loader2, RefreshCw, X } from 'lucide-react'
import { open as openFolderDialog } from '@tauri-apps/plugin-dialog'
import { useProjectStore } from '../lib/projectStore'

/** Choose the project folder that questions are answered from. */
export function ProjectChip() {
  const summary = useProjectStore((s) => s.summary)
  const busy = useProjectStore((s) => s.busy)
  const error = useProjectStore((s) => s.error)
  const openProject = useProjectStore((s) => s.open)
  const refresh = useProjectStore((s) => s.refresh)
  const clear = useProjectStore((s) => s.clear)

  const choose = async () => {
    try {
      const folder = await openFolderDialog({ directory: true, multiple: false })
      if (typeof folder === 'string') await openProject(folder)
    } catch (err) {
      console.error('Folder dialog failed:', err)
    }
  }

  if (busy) {
    return (
      <span className="inline-flex items-center gap-1 text-xs text-slate-500 dark:text-slate-400" role="status">
        <Loader2 className="h-3.5 w-3.5 animate-spin" aria-hidden="true" />
        Reading the project…
      </span>
    )
  }

  if (!summary) {
    return (
      <span className="inline-flex flex-col">
        <button
          type="button"
          onClick={choose}
          className="btn-ghost px-2 py-1 text-xs"
          title="Pick a folder so AiMitra can answer questions about its code"
        >
          <FolderOpen className="h-3.5 w-3.5" aria-hidden="true" />
          <span>Ask about a project</span>
        </button>
        {error && <span className="text-xs text-red-600 dark:text-red-400">{error}</span>}
      </span>
    )
  }

  const languages = summary.languages.slice(0, 3).map(([name]) => name).join(', ')
  return (
    <span
      className="inline-flex items-center gap-1.5 rounded-full bg-brand-50 px-2.5 py-1 text-xs text-brand-800 dark:bg-brand-900/30 dark:text-brand-200"
      title={`${summary.root}\n${summary.files} files, ${summary.skipped} skipped${summary.truncated ? ' (project is large: only part was read)' : ''}`}
    >
      <FolderOpen className="h-3.5 w-3.5" aria-hidden="true" />
      <span className="font-medium">{summary.name}</span>
      <span className="opacity-75">
        {summary.files} files{languages ? ` · ${languages}` : ''}
        {summary.truncated ? ' · partial' : ''}
      </span>
      <button type="button" onClick={refresh} aria-label="Re-scan the project" title="Re-scan" className="hover:text-brand-600">
        <RefreshCw className="h-3 w-3" />
      </button>
      <button type="button" onClick={clear} aria-label="Stop using this project" title="Stop using this project" className="hover:text-red-600">
        <X className="h-3 w-3" />
      </button>
    </span>
  )
}
