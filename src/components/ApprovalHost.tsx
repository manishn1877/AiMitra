import { useEffect, useState } from 'react'
import { listen } from '@tauri-apps/api/event'
import { ShieldAlert, ShieldQuestion } from 'lucide-react'
import { api, type ApprovalRequest } from '../lib/api'

interface Pending {
  id: string
  request: ApprovalRequest
}

/** Shows one approval card at a time for every tool call that needs the user's say-so. */
export function ApprovalHost() {
  const [queue, setQueue] = useState<Pending[]>([])

  useEffect(() => {
    let off: (() => void) | undefined
    let cancelled = false
    listen<Pending>('tool:approval', (e) => setQueue((q) => [...q, e.payload])).then((u) => {
      if (cancelled) u()
      else off = u
    })
    return () => {
      cancelled = true
      off?.()
    }
  }, [])

  const cur = queue[0]
  if (!cur) return null
  const { request: r } = cur
  const answer = (decision: 'allow_once' | 'allow_always' | 'deny') => {
    void api.toolApprovalRespond(cur.id, decision)
    setQueue((q) => q.slice(1))
  }
  const high = r.risk === 'high'

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-slate-950/50 p-4 backdrop-blur-sm" role="dialog" aria-modal="true" aria-label="Approve tool call">
      <div className="w-full max-w-lg animate-fade-in rounded-2xl border border-slate-200 bg-white p-5 shadow-2xl dark:border-slate-700 dark:bg-slate-900">
        <div className="flex items-start gap-3">
          {high ? <ShieldAlert className="mt-0.5 h-6 w-6 text-amber-500" /> : <ShieldQuestion className="mt-0.5 h-6 w-6 text-brand-500" />}
          <div className="min-w-0 flex-1">
            <h3 className="font-semibold">Allow “{r.tool}”?</h3>
            <p className="text-sm text-slate-500">From {r.server === 'built-in' ? 'an AiMitra agent' : `the tool server “${r.server}”`}{high ? ' · can change things outside the chat' : ''}</p>
            {r.description && <p className="mt-2 text-sm">{r.description}</p>}
            <pre className="mt-3 max-h-48 overflow-auto rounded-lg bg-slate-100 p-3 text-xs dark:bg-slate-800">{JSON.stringify(r.args, null, 2)}</pre>
            {queue.length > 1 && <p className="mt-2 text-xs text-slate-500">{queue.length - 1} more waiting</p>}
          </div>
        </div>
        <div className="mt-5 flex flex-wrap justify-end gap-2">
          <button type="button" className="btn-secondary px-3 py-1.5 text-sm" onClick={() => answer('deny')}>Deny</button>
          {r.server !== 'built-in' && <button type="button" className="btn-secondary px-3 py-1.5 text-sm" onClick={() => answer('allow_always')}>Always allow this tool</button>}
          <button type="button" className="btn-primary px-3 py-1.5 text-sm" onClick={() => answer('allow_once')} autoFocus>Allow once</button>
        </div>
        <p className="mt-3 text-[11px] text-slate-400">No answer within 2 minutes counts as Deny.</p>
      </div>
    </div>
  )
}
