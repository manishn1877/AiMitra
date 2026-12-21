import { useEffect, useState } from 'react'
import { CheckCircle2, KeyRound, Loader2, Plug, Plus, Trash2, XCircle } from 'lucide-react'
import { api, type ConnectionStatus, type ProviderInput, type ProviderKind, type ProviderView } from '../lib/api'
import { useModelStore } from '../lib/modelStore'
import { Card, ErrorLine, Field, inputCls, Page, msg } from './ui'

const KIND_LABEL: Record<ProviderKind, string> = {
  openai_compat: 'OpenAI-compatible (OpenAI, LM Studio, vLLM, OpenRouter…)',
  ollama: 'Ollama',
  anthropic: 'Anthropic',
  gemini: 'Google Gemini',
}

interface Draft extends ProviderInput {
  isNew: boolean
  headersText: string
}

const toDraft = (p: ProviderView, isNew = false): Draft => ({
  id: p.id, name: p.name, kind: p.kind, baseUrl: p.baseUrl, enabled: p.enabled, extraHeaders: p.extraHeaders,
  headersText: Object.entries(p.extraHeaders ?? {}).map(([k, v]) => `${k}: ${v}`).join('\n'), apiKey: '', isNew,
})

function parseHeaders(text: string): Record<string, string> {
  const out: Record<string, string> = {}
  for (const line of text.split('\n')) {
    const i = line.indexOf(':')
    if (i > 0 && line.slice(0, i).trim()) out[line.slice(0, i).trim()] = line.slice(i + 1).trim()
  }
  return out
}

export function ConnectionsPanel() {
  const { providers, secretBackend, refresh } = useModelStore()
  const [presets, setPresets] = useState<ProviderView[]>([])
  const [draft, setDraft] = useState<Draft | null>(null)
  const [status, setStatus] = useState<Record<string, ConnectionStatus | 'busy'>>({})
  const [error, setError] = useState('')

  useEffect(() => {
    void refresh()
    api.providerPresets().then(setPresets).catch(() => undefined)
  }, [refresh])

  const input = (d: Draft): ProviderInput => ({
    id: d.id, name: d.name.trim(), kind: d.kind, baseUrl: d.baseUrl.trim(), enabled: d.enabled,
    extraHeaders: parseHeaders(d.headersText), apiKey: d.apiKey || undefined,
  })

  const test = async (d: Draft) => {
    setStatus((s) => ({ ...s, [d.id]: 'busy' }))
    try {
      const r = await api.providerTest(input(d))
      setStatus((s) => ({ ...s, [d.id]: r }))
    } catch (e) {
      setStatus((s) => ({ ...s, [d.id]: { ok: false, latencyMs: 0, message: msg(e), modelCount: 0 } }))
    }
  }

  const save = async () => {
    if (!draft) return
    setError('')
    try {
      await api.providerSave(input(draft))
      setDraft(null)
      await refresh()
    } catch (e) {
      setError(msg(e))
    }
  }

  const remove = async (p: ProviderView) => {
    if (!confirm(`Remove “${p.name}”? Its stored API key is deleted too.`)) return
    try {
      await api.providerDelete(p.id)
      await refresh()
    } catch (e) {
      setError(msg(e))
    }
  }

  const unused = presets.filter((pr) => !providers.some((p) => p.id === pr.id))

  return (
    <Page title="Connections" subtitle="Use models from this computer or from any provider. API keys are stored in your operating system's keychain, never in the chat database or in logs.">
      <ErrorLine>{error}</ErrorLine>
      {secretBackend === 'file' && (
        <p className="rounded-lg bg-amber-50 px-3 py-2 text-sm text-amber-800 dark:bg-amber-950/40 dark:text-amber-200">
          No system keychain was found, so keys are kept in a private file readable only by you.
        </p>
      )}
      {providers.map((p) => {
        const st = status[p.id]
        return (
          <Card key={p.id}>
            <div className="flex items-center gap-3">
              <Plug className="h-5 w-5 text-brand-500" />
              <div className="min-w-0 flex-1">
                <p className="font-medium">{p.name} {p.builtin && <span className="badge-info ml-1">built in</span>}{!p.enabled && <span className="badge-warning ml-1">off</span>}</p>
                <p className="truncate text-xs text-slate-500">{p.kind === 'openai_compat' ? 'OpenAI-compatible' : p.kind} · {p.baseUrl}{p.hasApiKey && ' · key saved'}</p>
              </div>
              {!p.builtin && (
                <>
                  <button type="button" className="btn-secondary px-3 py-1 text-sm" onClick={() => void test(toDraft(p))}>Test</button>
                  <button type="button" className="btn-secondary px-3 py-1 text-sm" onClick={() => setDraft(toDraft(p))}>Edit</button>
                  <button type="button" className="btn-ghost p-2 text-red-500" onClick={() => void remove(p)} aria-label={`Remove ${p.name}`}><Trash2 className="h-4 w-4" /></button>
                </>
              )}
            </div>
            {st === 'busy' && <p className="mt-2 flex items-center gap-2 text-sm text-slate-500"><Loader2 className="h-4 w-4 animate-spin" /> Testing…</p>}
            {st && st !== 'busy' && (
              <p className={`mt-2 flex items-center gap-2 text-sm ${st.ok ? 'text-green-600' : 'text-red-600'}`}>
                {st.ok ? <CheckCircle2 className="h-4 w-4" /> : <XCircle className="h-4 w-4" />}
                {st.ok ? `Connected · ${st.modelCount} models · ${st.latencyMs} ms` : st.message}
              </p>
            )}
          </Card>
        )
      })}

      {draft ? (
        <Card className="space-y-3 border-brand-300 dark:border-brand-700">
          <h3 className="font-semibold">{draft.isNew ? 'Add a connection' : `Edit ${draft.name}`}</h3>
          <Field label="Name"><input className={inputCls} value={draft.name} onChange={(e) => setDraft({ ...draft, name: e.target.value })} /></Field>
          <Field label="Type">
            <select className={inputCls} value={draft.kind} disabled={!draft.isNew} onChange={(e) => setDraft({ ...draft, kind: e.target.value as ProviderKind })}>
              {(Object.keys(KIND_LABEL) as ProviderKind[]).map((k) => <option key={k} value={k}>{KIND_LABEL[k]}</option>)}
            </select>
          </Field>
          <Field label="Address" hint="Remote providers must use https. Local servers may use http://127.0.0.1."><input className={inputCls} value={draft.baseUrl} onChange={(e) => setDraft({ ...draft, baseUrl: e.target.value })} /></Field>
          <Field label="API key" hint={draft.isNew ? 'Optional for local servers.' : 'Leave empty to keep the saved key.'}>
            <div className="relative">
              <KeyRound className="pointer-events-none absolute left-3 top-2.5 h-4 w-4 text-slate-400" />
              <input type="password" autoComplete="off" className={`${inputCls} pl-9`} value={draft.apiKey ?? ''} onChange={(e) => setDraft({ ...draft, apiKey: e.target.value })} />
            </div>
          </Field>
          {!draft.isNew && providers.find((p) => p.id === draft.id)?.hasApiKey && (
            <label className="flex items-center gap-2 text-sm"><input type="checkbox" className="accent-brand-600" checked={!!draft.clearKey} onChange={(e) => setDraft({ ...draft, clearKey: e.target.checked })} /> Delete the saved key</label>
          )}
          <Field label="Extra headers" hint="One per line, Name: value. Optional."><textarea rows={2} className={inputCls} value={draft.headersText} onChange={(e) => setDraft({ ...draft, headersText: e.target.value })} /></Field>
          <label className="flex items-center gap-2 text-sm"><input type="checkbox" className="accent-brand-600" checked={draft.enabled} onChange={(e) => setDraft({ ...draft, enabled: e.target.checked })} /> Enabled</label>
          {status[draft.id] && status[draft.id] !== 'busy' && (
            <p className={`text-sm ${(status[draft.id] as ConnectionStatus).ok ? 'text-green-600' : 'text-red-600'}`}>
              {(status[draft.id] as ConnectionStatus).ok ? `Works · ${(status[draft.id] as ConnectionStatus).modelCount} models found` : (status[draft.id] as ConnectionStatus).message}
            </p>
          )}
          <div className="flex justify-end gap-2">
            <button type="button" className="btn-ghost px-3 py-1.5 text-sm" onClick={() => setDraft(null)}>Cancel</button>
            <button type="button" className="btn-secondary px-3 py-1.5 text-sm" onClick={() => void test(draft)}>Test connection</button>
            <button type="button" className="btn-primary px-3 py-1.5 text-sm" onClick={() => void save()}>Save</button>
          </div>
        </Card>
      ) : (
        <div className="flex flex-wrap gap-2">
          {unused.map((pr) => (
            <button key={pr.id} type="button" className="btn-secondary flex items-center gap-1.5 px-3 py-1.5 text-sm" onClick={() => setDraft(toDraft(pr, true))}><Plus className="h-4 w-4" /> {pr.name}</button>
          ))}
          <button type="button" className="btn-secondary flex items-center gap-1.5 px-3 py-1.5 text-sm" onClick={() => setDraft({ ...toDraft({ id: `custom-${Date.now().toString(36)}`, name: 'Custom server', kind: 'openai_compat', baseUrl: 'http://127.0.0.1:8000/v1', enabled: true, extraHeaders: {}, hasApiKey: false }, true) })}><Plus className="h-4 w-4" /> Custom OpenAI-compatible</button>
        </div>
      )}
    </Page>
  )
}
