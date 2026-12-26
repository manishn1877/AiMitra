import { useCallback, useEffect, useState } from 'react'
import { Plus, Trash2 } from 'lucide-react'
import { api, type Skill } from '../lib/api'
import { STARTER_SKILLS } from '../lib/starterSkills'
import { Card, ErrorLine, Field, inputCls, msg } from './ui'

const blank: Skill = { name: '', description: '', enabled: true, userInvocable: true, modelInvocable: true, body: '' }

/** Skills are saved instructions. They are text only; AiMitra never runs anything inside a skill folder. */
export function SkillsSection() {
  const [skills, setSkills] = useState<Skill[]>([])
  const [problems, setProblems] = useState<[string, string][]>([])
  const [dir, setDir] = useState('')
  const [form, setForm] = useState<(Skill & { isNew: boolean }) | null>(null)
  const [error, setError] = useState('')

  const load = useCallback(async () => {
    try {
      const r = await api.skillList()
      setSkills(r.skills)
      setProblems(r.problems)
      setDir(r.dir)
    } catch (e) {
      setError(msg(e))
    }
  }, [])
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

  // Starters are only added by name, so a skill you already have is never overwritten.
  const missing = STARTER_SKILLS.filter((s) => !skills.some((k) => k.name === s.name) && !problems.some(([n]) => n === s.name))
  const addStarters = () => act(async () => {
    for (const s of missing) await api.skillSave({ ...s, enabled: true, userInvocable: true, modelInvocable: true })
  })

  return (
    <div className="space-y-3">
      <div className="flex items-center justify-between pt-4">
        <div>
          <h3 className="font-semibold">Skills</h3>
          <p className="text-xs text-slate-500">Saved instructions you can reuse: type <code>/name</code> in a chat, or let an agent load them. Text only; nothing in a skill is ever run.</p>
        </div>
        <button type="button" className="btn-secondary flex items-center gap-1.5 px-3 py-1.5 text-sm" onClick={() => setForm({ ...blank, isNew: true })}><Plus className="h-4 w-4" /> New skill</button>
      </div>
      <ErrorLine>{error}</ErrorLine>
      {dir && missing.length > 0 && (
        <button type="button" className="btn-secondary px-3 py-1.5 text-sm" onClick={() => void addStarters()}>Add starter skills ({missing.length})</button>
      )}
      {skills.length === 0 && !form && <p className="text-sm text-slate-500">No skills yet. Example: “code-review — review a change for bugs and unclear names”.</p>}
      {skills.map((k) => (
        <Card key={k.name} className="flex items-center gap-3">
          <input type="checkbox" className="accent-brand-600" checked={k.enabled} onChange={(e) => void act(() => api.skillSetEnabled(k.name, e.target.checked))} aria-label={`Enable ${k.name}`} />
          <div className="min-w-0 flex-1">
            <p className="font-medium">/{k.name}</p>
            <p className="truncate text-xs text-slate-500">{k.description}{!k.userInvocable && ' · agents only'}{!k.modelInvocable && ' · you only'}</p>
          </div>
          <button type="button" className="btn-secondary px-3 py-1 text-sm" onClick={() => setForm({ ...k, isNew: false })}>Edit</button>
          <button type="button" className="btn-ghost p-2 text-red-500" aria-label={`Delete ${k.name}`} onClick={() => confirm(`Delete the skill “${k.name}”?`) && void act(() => api.skillDelete(k.name))}><Trash2 className="h-4 w-4" /></button>
        </Card>
      ))}
      {problems.map(([name, why]) => <p key={name} className="rounded-lg bg-amber-50 px-3 py-2 text-xs text-amber-800 dark:bg-amber-950/40 dark:text-amber-200">Skill folder “{name}” could not be loaded: {why}</p>)}
      {form && (
        <Card className="space-y-3 border-brand-300 dark:border-brand-700">
          <Field label="Name" hint="Lowercase letters, digits and dashes. This is the /command."><input className={inputCls} value={form.name} disabled={!form.isNew} onChange={(e) => setForm({ ...form, name: e.target.value.toLowerCase().replace(/[^a-z0-9-]/g, '-') })} /></Field>
          <Field label="Description" hint="One line. Tells you, and the model, when to use it."><input className={inputCls} maxLength={300} value={form.description} onChange={(e) => setForm({ ...form, description: e.target.value })} /></Field>
          <Field label="Instructions"><textarea className={inputCls} rows={8} value={form.body} onChange={(e) => setForm({ ...form, body: e.target.value })} /></Field>
          <div className="flex gap-4 text-sm">
            <label className="flex items-center gap-2"><input type="checkbox" className="accent-brand-600" checked={form.userInvocable} onChange={(e) => setForm({ ...form, userInvocable: e.target.checked })} /> I can use it with /name</label>
            <label className="flex items-center gap-2"><input type="checkbox" className="accent-brand-600" checked={form.modelInvocable} onChange={(e) => setForm({ ...form, modelInvocable: e.target.checked })} /> Agents can load it</label>
          </div>
          <div className="flex justify-end gap-2">
            <button type="button" className="btn-ghost px-3 py-1.5 text-sm" onClick={() => setForm(null)}>Cancel</button>
            <button type="button" className="btn-primary px-4 py-1.5 text-sm" disabled={!form.name || !form.description.trim() || !form.body.trim()} onClick={() => void act(async () => { const { isNew: _n, ...skill } = form; await api.skillSave(skill); setForm(null) })}>Save skill</button>
          </div>
        </Card>
      )}
      {dir && <p className="text-[11px] text-slate-400">Stored as folders with a SKILL.md file in: {dir}</p>}
    </div>
  )
}
