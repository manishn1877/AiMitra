import { useCallback, useEffect, useState } from 'react'
import { Check, Download, Pin, PinOff, Trash2, Upload, X } from 'lucide-react'
import { api, type Memory } from '../lib/api'
import { Card, Empty, ErrorLine, inputCls, Page, msg } from './ui'

const KINDS = ['fact', 'preference', 'project', 'instruction'] as const

export function MemoryPanel() {
  const [items, setItems] = useState<Memory[]>([])
  const [text, setText] = useState('')
  const [kind, setKind] = useState<string>('fact')
  const [filter, setFilter] = useState('')
  const [error, setError] = useState('')

  const load = useCallback(async () => {
    try {
      setItems(await api.memoryList({ text: filter || undefined }))
    } catch (e) {
      setError(msg(e))
    }
  }, [filter])
  useEffect(() => void load(), [load])

  const act = async (f: () => Promise<unknown>) => {
    setError('')
    try {
      await f()
      await load()
    } catch (e) {
      setError(msg(e))
    }
  }

  const exportAll = async () => {
    const blob = new Blob([await api.memoryExport()], { type: 'application/json' })
    const a = document.createElement('a')
    a.href = URL.createObjectURL(blob)
    a.download = 'aimitra-memory.json'
    a.click()
    URL.revokeObjectURL(a.href)
  }
  const importFile = async (f: File | undefined) => {
    if (f) await act(() => f.text().then((t) => api.memoryImport(t)))
  }

  const pending = items.filter((m) => m.status === 'pending')
  const active = items.filter((m) => m.status === 'active')

  return (
    <Page title="Memory" subtitle="Things AiMitra remembers about you across chats. Nothing is saved without your approval, and you can see, edit or delete everything here.">
      <ErrorLine>{error}</ErrorLine>
      {pending.length > 0 && (
        <Card className="border-brand-300 dark:border-brand-700">
          <h3 className="mb-2 font-semibold">Waiting for your approval</h3>
          <ul className="space-y-2">
            {pending.map((m) => (
              <li key={m.id} className="flex items-center gap-2 text-sm">
                <span className="flex-1">{m.content}</span>
                <button type="button" className="btn-ghost p-1.5 text-green-600" onClick={() => void act(() => api.memoryApprove(m.id))} aria-label="Approve"><Check className="h-4 w-4" /></button>
                <button type="button" className="btn-ghost p-1.5" onClick={() => void act(() => api.memoryReject(m.id))} aria-label="Reject"><X className="h-4 w-4" /></button>
              </li>
            ))}
          </ul>
        </Card>
      )}
      <Card>
        <form className="flex gap-2" onSubmit={(e) => { e.preventDefault(); if (text.trim()) void act(async () => { await api.memoryCreate(text.trim(), kind); setText('') }) }}>
          <input className={inputCls} placeholder="Add something to remember, e.g. “I prefer short answers”" value={text} onChange={(e) => setText(e.target.value)} maxLength={1000} />
          <select className={`${inputCls} w-40`} value={kind} onChange={(e) => setKind(e.target.value)} aria-label="Kind">{KINDS.map((k) => <option key={k}>{k}</option>)}</select>
          <button type="submit" className="btn-primary px-4 text-sm">Add</button>
        </form>
      </Card>
      <div className="flex items-center gap-2">
        <input className={inputCls} placeholder="Search memories" value={filter} onChange={(e) => setFilter(e.target.value)} />
        <button type="button" className="btn-secondary flex items-center gap-1.5 px-3 py-2 text-sm" onClick={() => void exportAll()}><Download className="h-4 w-4" /> Export</button>
        <label className="btn-secondary flex cursor-pointer items-center gap-1.5 px-3 py-2 text-sm"><Upload className="h-4 w-4" /> Import<input type="file" accept="application/json" hidden onChange={(e) => void importFile(e.target.files?.[0])} /></label>
        {active.length > 0 && <button type="button" className="btn-danger px-3 py-2 text-sm" onClick={() => confirm('Delete every memory?') && void act(() => api.memoryDeleteAll())}>Delete all</button>}
      </div>
      {active.length === 0 ? <Empty>No memories yet. Add one above, or approve suggestions that appear after a chat.</Empty> : (
        <ul className="space-y-2">
          {active.map((m) => (
            <li key={m.id} className="flex items-center gap-3 rounded-xl border border-slate-200 bg-white p-3 text-sm dark:border-slate-700 dark:bg-slate-900">
              <input type="checkbox" className="accent-brand-600" checked={m.enabled} onChange={(e) => void act(() => api.memorySetEnabled(m.id, e.target.checked))} aria-label="Use this memory" title="Use this memory" />
              <div className="min-w-0 flex-1">
                <p className={m.enabled ? '' : 'text-slate-400 line-through'}>{m.content}</p>
                <p className="text-xs text-slate-500">{m.kind} · {m.scope}{m.source === 'suggested' ? ' · suggested by AI, approved by you' : ''}</p>
              </div>
              <button type="button" className="btn-ghost p-1.5" onClick={() => void act(() => api.memorySetPinned(m.id, !m.pinned))} title={m.pinned ? 'Unpin' : 'Always include'}>{m.pinned ? <PinOff className="h-4 w-4" /> : <Pin className="h-4 w-4" />}</button>
              <button type="button" className="btn-ghost p-1.5 text-red-500" onClick={() => void act(() => api.memoryDelete(m.id))} aria-label="Delete"><Trash2 className="h-4 w-4" /></button>
            </li>
          ))}
        </ul>
      )}
    </Page>
  )
}
