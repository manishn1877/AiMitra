import { useMemo, useRef, useState } from 'react'
import { listen } from '@tauri-apps/api/event'
import { Loader2, Square } from 'lucide-react'
import { api, type CompareResult } from '../lib/api'
import { useModelStore, providerNames } from '../lib/modelStore'
import { formatRef, parseRef } from '../lib/modelRef'
import { MessageContent } from './MessageContent'
import { Card, ErrorLine, inputCls, Page, msg } from './ui'

/** Sends one prompt to 2–4 models at once and shows the answers side by side. Nothing is saved. */
export function ComparePanel() {
  const { all, providers } = useModelStore()
  const names = useMemo(() => providerNames(providers), [providers])
  const options = all.flatMap((g) => g.models.map((m) => ({ ref: formatRef(g.providerId, m.id), label: `${m.name} · ${names[g.providerId] ?? g.providerId}` })))
  const [picked, setPicked] = useState<string[]>([])
  const [prompt, setPrompt] = useState('')
  const [texts, setTexts] = useState<Record<number, string>>({})
  const [results, setResults] = useState<CompareResult[] | null>(null)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const reqId = useRef('')

  const toggle = (r: string) => setPicked((p) => (p.includes(r) ? p.filter((x) => x !== r) : p.length < 4 ? [...p, r] : p))

  const run = async () => {
    const targets = picked.map(parseRef).filter((r): r is NonNullable<typeof r> => !!r)
    setError(''); setResults(null); setTexts({}); setBusy(true)
    const id = `cmp-${Date.now()}`
    reqId.current = id
    const off = await listen<{ requestId: string; text: string }>('chat:token', (e) => {
      const [base, idx] = e.payload.requestId.split(':')
      if (base === id && idx !== undefined) setTexts((t) => ({ ...t, [+idx]: (t[+idx] ?? '') + e.payload.text }))
    })
    try {
      setResults(await api.chatCompare(id, prompt.trim(), targets))
    } catch (e) {
      setError(msg(e))
    } finally {
      off()
      setBusy(false)
    }
  }

  return (
    <Page title="Compare models" subtitle="Ask the same question to several models and read the answers side by side. Comparisons are not saved to your chats." wide>
      <ErrorLine>{error}</ErrorLine>
      <Card className="space-y-3">
        <p className="text-sm font-medium">Pick 2–4 models <span className="font-normal text-slate-500">({picked.length} selected)</span></p>
        {options.length === 0 ? <p className="text-sm text-slate-500">No models available yet. Add a connection first.</p> : (
          <div className="flex max-h-40 flex-wrap gap-2 overflow-y-auto">
            {options.map((o) => (
              <button key={o.ref} type="button" aria-pressed={picked.includes(o.ref)} onClick={() => toggle(o.ref)} className={`rounded-full border px-3 py-1 text-xs transition ${picked.includes(o.ref) ? 'border-brand-500 bg-brand-50 text-brand-700 dark:bg-brand-900/30 dark:text-brand-200' : 'border-slate-300 hover:border-brand-400 dark:border-slate-600'}`}>{o.label}</button>
            ))}
          </div>
        )}
        <textarea className={inputCls} rows={3} placeholder="Your prompt" value={prompt} onChange={(e) => setPrompt(e.target.value)} />
        <div className="flex justify-end gap-2">
          {busy && <button type="button" className="btn-secondary flex items-center gap-1.5 px-3 py-1.5 text-sm" onClick={() => void api.chatCancel(reqId.current)}><Square className="h-3.5 w-3.5" /> Stop</button>}
          <button type="button" className="btn-primary flex items-center gap-2 px-4 py-1.5 text-sm" disabled={busy || picked.length < 2 || !prompt.trim()} onClick={() => void run()}>{busy && <Loader2 className="h-4 w-4 animate-spin" />} Compare</button>
        </div>
      </Card>
      {(busy || results) && (
        <div className={`grid gap-3 ${picked.length > 2 ? 'lg:grid-cols-2' : 'md:grid-cols-2'}`}>
          {picked.map((r, i) => {
            const res = results?.find((x) => x.index === i)
            const ref = parseRef(r)!
            return (
              <Card key={r} className="min-w-0">
                <p className="mb-2 text-sm font-semibold">{ref.model} <span className="font-normal text-slate-500">· {names[ref.providerId] ?? ref.providerId}</span></p>
                {res?.error ? <p className="text-sm text-red-600">{res.error}</p> : <MessageContent content={res?.outcome?.text ?? texts[i] ?? ''} />}
                {res?.outcome && <p className="mt-2 text-[11px] text-slate-500">{(res.outcome.durationMs / 1000).toFixed(1)} s{res.outcome.tokensPerSecond ? ` · ${res.outcome.tokensPerSecond.toFixed(1)} tok/s` : ''}{res.outcome.firstTokenMs ? ` · first token ${(res.outcome.firstTokenMs / 1000).toFixed(1)} s` : ''}{res.outcome.completionTokens ? ` · ${res.outcome.completionTokens} tokens` : ''}</p>}
              </Card>
            )
          })}
        </div>
      )}
    </Page>
  )
}
