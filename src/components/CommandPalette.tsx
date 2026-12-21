import { useEffect, useMemo, useRef, useState } from 'react'
import { MessageSquare, Plus, Search } from 'lucide-react'
import { cn } from '../lib/utils'
import { useConvStore } from '../lib/convStore'
import { VIEW_LIST, type View } from '../lib/views'

interface Item {
  id: string
  label: string
  hint: string
  run: () => void
}

/** Ctrl+K: type to jump to a page, start a chat or open a recent chat. */
export function CommandPalette({ onClose, onView }: { onClose: () => void; onView: (v: View) => void }) {
  const { conversations, select } = useConvStore()
  const [q, setQ] = useState('')
  const [i, setI] = useState(0)
  const input = useRef<HTMLInputElement>(null)

  const items: Item[] = useMemo(() => {
    const all: Item[] = [
      { id: 'new', label: 'New chat', hint: 'Action', run: () => { void select(null); onView('chat') } },
      ...VIEW_LIST.map((v) => ({ id: v.id, label: v.label, hint: 'Page', run: () => onView(v.id) })),
      ...conversations.slice(0, 30).map((c) => ({ id: c.id, label: c.title, hint: 'Chat', run: () => { void select(c.id); onView('chat') } })),
    ]
    const n = q.trim().toLowerCase()
    return (n ? all.filter((x) => x.label.toLowerCase().includes(n)) : all).slice(0, 12)
  }, [q, conversations, select, onView])

  useEffect(() => input.current?.focus(), [])
  useEffect(() => setI(0), [q])

  const pick = (it?: Item) => {
    if (!it) return
    it.run()
    onClose()
  }

  return (
    <div className="fixed inset-0 z-50 flex items-start justify-center bg-slate-950/40 p-4 pt-[15vh] backdrop-blur-sm" onClick={onClose} role="dialog" aria-modal="true" aria-label="Command palette">
      <div className="w-full max-w-lg animate-fade-in overflow-hidden rounded-2xl border border-slate-200 bg-white shadow-2xl dark:border-slate-700 dark:bg-slate-900" onClick={(e) => e.stopPropagation()}>
        <div className="flex items-center gap-2 border-b border-slate-200 px-4 dark:border-slate-700">
          <Search className="h-4 w-4 text-slate-400" />
          <input
            ref={input}
            value={q}
            onChange={(e) => setQ(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === 'Escape') onClose()
              else if (e.key === 'ArrowDown') { e.preventDefault(); setI((x) => Math.min(x + 1, items.length - 1)) }
              else if (e.key === 'ArrowUp') { e.preventDefault(); setI((x) => Math.max(x - 1, 0)) }
              else if (e.key === 'Enter') pick(items[i])
            }}
            placeholder="Go to a page or chat…"
            className="w-full bg-transparent py-3 text-sm outline-none"
            aria-label="Command"
          />
        </div>
        <ul className="max-h-80 overflow-y-auto p-1.5" role="listbox">
          {items.length === 0 && <li className="px-3 py-4 text-center text-sm text-slate-500">Nothing found.</li>}
          {items.map((it, idx) => (
            <li key={it.id} role="option" aria-selected={idx === i}>
              <button type="button" onMouseEnter={() => setI(idx)} onClick={() => pick(it)} className={cn('flex w-full items-center gap-3 rounded-lg px-3 py-2 text-left text-sm', idx === i && 'bg-brand-50 text-brand-700 dark:bg-brand-900/30 dark:text-brand-200')}>
                {it.hint === 'Chat' ? <MessageSquare className="h-4 w-4" /> : it.id === 'new' ? <Plus className="h-4 w-4" /> : <span className="w-4" />}
                <span className="flex-1 truncate">{it.label}</span><span className="text-xs text-slate-400">{it.hint}</span>
              </button>
            </li>
          ))}
        </ul>
      </div>
    </div>
  )
}
