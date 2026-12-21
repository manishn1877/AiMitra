import { useEffect, useState } from 'react'
import { Plus, Trash2 } from 'lucide-react'
import { api, type Persona } from '../lib/api'
import { useConvStore } from '../lib/convStore'
import { useModelStore } from '../lib/modelStore'
import { formatRef } from '../lib/modelRef'
import { usePrefs } from '../lib/prefs'
import { SkillsSection } from './SkillsSection'
import { Card, ErrorLine, Field, inputCls, Page, msg } from './ui'

interface Form {
  id?: string
  name: string
  description: string
  systemPrompt: string
  temperature: string
  maxTokens: string
}
const blank: Form = { name: '', description: '', systemPrompt: '', temperature: '', maxTokens: '' }

const num = (s: string) => (s.trim() === '' || Number.isNaN(Number(s)) ? undefined : Number(s))

export function PersonasPanel() {
  const { personas, refresh } = useConvStore()
  const { all } = useModelStore()
  const legacy = usePrefs((s) => s.customInstructions)
  const [form, setForm] = useState<Form | null>(null)
  const [instructions, setInstructions] = useState('')
  const [saved, setSaved] = useState(false)
  const [embedding, setEmbedding] = useState('')
  const [error, setError] = useState('')

  useEffect(() => {
    void (async () => {
      try {
        const cur = await api.settingGet<string>('custom_instructions')
        // Instructions written in older versions live in local storage; carry them over once.
        if (!cur && legacy) {
          await api.settingSet('custom_instructions', legacy)
          setInstructions(legacy)
        } else setInstructions(cur ?? '')
        const e = await api.settingGet<{ providerId: string; model: string }>('embedding')
        setEmbedding(e ? formatRef(e.providerId, e.model) : '')
      } catch (e) {
        setError(msg(e))
      }
    })()
  }, [legacy])

  const edit = (p: Persona) =>
    setForm({
      id: p.id, name: p.name, description: p.description, systemPrompt: p.systemPrompt,
      temperature: String((p.params as { temperature?: number }).temperature ?? ''), maxTokens: String((p.params as { maxTokens?: number }).maxTokens ?? ''),
    })

  const save = async () => {
    if (!form) return
    setError('')
    try {
      await api.personaSave({
        id: form.id, name: form.name.trim(), description: form.description, systemPrompt: form.systemPrompt,
        params: { temperature: num(form.temperature), maxTokens: num(form.maxTokens) },
      })
      setForm(null)
      await refresh()
    } catch (e) {
      setError(msg(e))
    }
  }

  const saveInstructions = async () => {
    try {
      await api.settingSet('custom_instructions', instructions.slice(0, 4000))
      setSaved(true)
      setTimeout(() => setSaved(false), 1500)
    } catch (e) {
      setError(msg(e))
    }
  }

  const saveEmbedding = async (v: string) => {
    setEmbedding(v)
    const i = v.indexOf('::')
    try {
      await api.settingSet('embedding', i > 0 ? { providerId: v.slice(0, i), model: v.slice(i + 2) } : null)
    } catch (e) {
      setError(msg(e))
    }
  }

  return (
    <Page title="Personalise" subtitle="Tell AiMitra how you like to work. Personas are reusable roles with their own instructions and settings.">
      <ErrorLine>{error}</ErrorLine>
      <Card className="space-y-2">
        <Field label="Custom instructions" hint="Added to every chat. Tone, language, coding style…">
          <textarea className={inputCls} rows={4} value={instructions} maxLength={4000} onChange={(e) => setInstructions(e.target.value)} />
        </Field>
        <div className="flex items-center justify-end gap-3">{saved && <span className="text-sm text-green-600">Saved</span>}<button type="button" className="btn-primary px-4 py-1.5 text-sm" onClick={() => void saveInstructions()}>Save</button></div>
      </Card>

      <div className="flex items-center justify-between pt-2">
        <h3 className="font-semibold">Personas</h3>
        <button type="button" className="btn-secondary flex items-center gap-1.5 px-3 py-1.5 text-sm" onClick={() => setForm(blank)}><Plus className="h-4 w-4" /> New persona</button>
      </div>
      {personas.length === 0 && !form && <p className="text-sm text-slate-500">No personas yet. Try “Code reviewer” or “Writing coach”.</p>}
      {personas.map((p) => (
        <Card key={p.id} className="flex items-center gap-3">
          <div className="min-w-0 flex-1"><p className="font-medium">{p.name}</p><p className="truncate text-xs text-slate-500">{p.description || p.systemPrompt}</p></div>
          <button type="button" className="btn-secondary px-3 py-1 text-sm" onClick={() => edit(p)}>Edit</button>
          <button type="button" className="btn-ghost p-2 text-red-500" aria-label={`Delete ${p.name}`} onClick={() => confirm(`Delete “${p.name}”?`) && void api.personaDelete(p.id).then(refresh)}><Trash2 className="h-4 w-4" /></button>
        </Card>
      ))}
      {form && (
        <Card className="space-y-3 border-brand-300 dark:border-brand-700">
          <Field label="Name"><input className={inputCls} value={form.name} onChange={(e) => setForm({ ...form, name: e.target.value })} /></Field>
          <Field label="Description"><input className={inputCls} value={form.description} onChange={(e) => setForm({ ...form, description: e.target.value })} /></Field>
          <Field label="Instructions"><textarea className={inputCls} rows={5} value={form.systemPrompt} onChange={(e) => setForm({ ...form, systemPrompt: e.target.value })} /></Field>
          <div className="grid grid-cols-2 gap-3">
            <Field label="Temperature" hint="0 = precise, 1 = creative. Empty = default."><input className={inputCls} inputMode="decimal" value={form.temperature} onChange={(e) => setForm({ ...form, temperature: e.target.value })} /></Field>
            <Field label="Max reply length (tokens)"><input className={inputCls} inputMode="numeric" value={form.maxTokens} onChange={(e) => setForm({ ...form, maxTokens: e.target.value })} /></Field>
          </div>
          <div className="flex justify-end gap-2"><button type="button" className="btn-ghost px-3 py-1.5 text-sm" onClick={() => setForm(null)}>Cancel</button><button type="button" className="btn-primary px-4 py-1.5 text-sm" disabled={!form.name.trim()} onClick={() => void save()}>Save persona</button></div>
        </Card>
      )}

      <SkillsSection />

      <h3 className="pt-4 font-semibold">Semantic search</h3>
      <Card>
        <Field label="Embedding model" hint="Optional. With one, documents and memories are also searched by meaning. Without it, AiMitra uses keyword search only and says so; nothing is faked.">
          <select className={inputCls} value={embedding} onChange={(e) => void saveEmbedding(e.target.value)}>
            <option value="">None (keyword search)</option>
            {all.filter((g) => g.providerId !== 'local').flatMap((g) => g.models.map((m) => <option key={formatRef(g.providerId, m.id)} value={formatRef(g.providerId, m.id)}>{m.name} · {g.providerId}</option>))}
          </select>
        </Field>
      </Card>
    </Page>
  )
}
