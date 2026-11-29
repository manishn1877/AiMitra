import { useEffect, useState } from 'react'
import { Eye, X } from 'lucide-react'

interface LivePreviewProps {
  html: string
  generating: boolean
  onClose: () => void
}

/** Shows the web page being written. It updates a few times a second while the reply streams. */
export function LivePreview({ html, generating, onClose }: LivePreviewProps) {
  const [shown, setShown] = useState(html)

  useEffect(() => {
    const timer = setTimeout(() => setShown(html), generating ? 400 : 0)
    return () => clearTimeout(timer)
  }, [html, generating])

  return (
    <aside className="flex w-[45%] min-w-[280px] flex-col border-l border-slate-200 bg-white dark:border-slate-700 dark:bg-slate-900" aria-label="Live preview">
      <div className="flex items-center gap-2 border-b border-slate-200 px-3 py-2 text-sm dark:border-slate-700">
        <Eye className="h-4 w-4 text-brand-500" aria-hidden="true" />
        <span className="font-medium text-slate-800 dark:text-slate-100">Live preview</span>
        {generating && <span className="animate-pulse text-xs text-brand-600 dark:text-brand-300">updating…</span>}
        <button type="button" onClick={onClose} className="btn-ghost ml-auto p-1" aria-label="Close preview" title="Close preview">
          <X className="h-4 w-4" />
        </button>
      </div>
      {/* Sandboxed: the generated page can run scripts but cannot touch AiMitra or your files. */}
      <iframe title="Live preview" srcDoc={shown} sandbox="allow-scripts allow-forms allow-modals" className="flex-1 bg-white" />
    </aside>
  )
}
