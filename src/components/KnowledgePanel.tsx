import { useCallback, useEffect, useState } from 'react'
import { open as openFileDialog } from '@tauri-apps/plugin-dialog'
import { FileText, FolderOpen, Loader2, RefreshCw, Search, Settings2, Sparkles, Trash2, Upload } from 'lucide-react'
import { api, type DocumentRecord, type Hit, type RagSettings } from '../lib/api'
import { useModelStore } from '../lib/modelStore'
import { parseRef } from '../lib/modelRef'
import { MessageContent } from './MessageContent'
import { Card, Empty, ErrorLine, Field, inputCls, Page, msg } from './ui'

const EXTS = ['pdf', 'docx', 'pptx', 'xlsx', 'html', 'htm', 'txt', 'md', 'csv', 'json', 'rs', 'py', 'js', 'ts', 'tsx', 'jsx', 'java', 'go', 'c', 'cpp', 'cs', 'html', 'css', 'yaml', 'yml', 'toml', 'sh']
const fmtBytes = (n: number) => (n > 1048576 ? `${(n / 1048576).toFixed(1)} MB` : `${Math.max(1, Math.round(n / 1024))} KB`)

export function KnowledgePanel() {
  const selected = useModelStore((s) => s.selected)
  const [docs, setDocs] = useState<DocumentRecord[]>([])
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const [info, setInfo] = useState('')
  const [q, setQ] = useState('')
  const [hits, setHits] = useState<Hit[] | null>(null)
  const [summary, setSummary] = useState<{ id: string; text: string } | null>(null)
  const [summarizing, setSummarizing] = useState<string | null>(null)
  const [cfg, setCfg] = useState<RagSettings | null>(null)
  const [showCfg, setShowCfg] = useState(false)

  const load = useCallback(async () => {
    try {
      setDocs(await api.docList())
    } catch (e) {
      setError(msg(e))
    }
  }, [])
  useEffect(() => void load(), [load])

  const add = async () => {
    setError('')
    setInfo('')
    const picked = await openFileDialog({ multiple: true, directory: false, filters: [{ name: 'Documents and code', extensions: EXTS }] })
    const paths = Array.isArray(picked) ? picked : typeof picked === 'string' ? [picked] : []
    if (paths.length === 0) return
    setBusy(true)
    try {
      const results = await api.docIngest(paths, 'global')
      const failed = results.filter((r) => r.error)
      if (failed.length) setError(failed.map((f) => `${f.path.split(/[\\/]/).pop()}: ${f.error}`).join('\n'))
      const n = results.length - failed.length
      if (n > 0) {
        setInfo(`Indexed ${n} file${n === 1 ? '' : 's'}.`)
        // Vector search only runs when an embedding model is configured; this is a no-op otherwise.
        api.embeddingsSync().catch(() => undefined)
      }
      await load()
    } catch (e) {
      setError(msg(e))
    } finally {
      setBusy(false)
    }
  }

  const addFolder = async () => {
    setError('')
    setInfo('')
    const picked = await openFileDialog({ directory: true, multiple: false })
    if (typeof picked !== 'string') return
    setBusy(true)
    try {
      const r = await api.docIngestFolder(picked, 'global')
      const parts = [`Indexed ${r.indexed.length} file${r.indexed.length === 1 ? '' : 's'}`, `${r.skipped} skipped (hidden, ignored, unsupported or links)`]
      if (r.truncated) parts.push('stopped at 500 files; add subfolders separately')
      setInfo(parts.join(' · ') + '.')
      if (r.failed.length) setError(r.failed.slice(0, 8).map(([p, why]) => `${p}: ${why}`).join('\n') + (r.failed.length > 8 ? `\n…and ${r.failed.length - 8} more` : ''))
      if (r.indexed.length) api.embeddingsSync().catch(() => undefined)
      await load()
    } catch (e) {
      setError(msg(e))
    } finally {
      setBusy(false)
    }
  }

  const rescan = async () => {
    setError('')
    setInfo('')
    setBusy(true)
    try {
      const r = await api.docReindex()
      setInfo(`Re-scanned: ${r.updated} updated, ${r.unchanged} unchanged${r.missing.length ? `, ${r.missing.length} missing on disk (kept)` : ''}.`)
      if (r.failed.length) setError(r.failed.map(([t, why]) => `${t}: ${why}`).join('\n'))
      if (r.updated) api.embeddingsSync().catch(() => undefined)
      await load()
    } catch (e) {
      setError(msg(e))
    } finally {
      setBusy(false)
    }
  }

  useEffect(() => {
    api.ragSettingsGet().then(setCfg).catch(() => undefined)
  }, [])

  const saveCfg = async (next: RagSettings) => {
    try {
      setCfg(await api.ragSettingsSet(next))
    } catch (e) {
      setError(msg(e))
    }
  }

  const search = async () => {
    if (!q.trim()) return setHits(null)
    try {
      setHits(await api.docSearch({ text: q.trim(), topK: 8 }))
    } catch (e) {
      setError(msg(e))
    }
  }

  const summarize = async (d: DocumentRecord) => {
    const ref = parseRef(selected)
    if (!ref) return setError('Choose a model in the chat first.')
    setSummarizing(d.id)
    setError('')
    try {
      setSummary({ id: d.id, text: await api.docSummarize(d.id, ref.providerId, ref.model) })
    } catch (e) {
      setError(msg(e))
    } finally {
      setSummarizing(null)
    }
  }

  return (
    <Page
      title="Knowledge"
      subtitle="Add documents once, then just ask questions in any chat. Answers cite the passages they used. Files are indexed on this computer."
      actions={
        <div className="flex gap-2">
          <button type="button" className="btn-secondary flex items-center gap-2 px-3 py-2 text-sm" disabled={busy} onClick={() => void addFolder()}><FolderOpen className="h-4 w-4" /> Add folder</button>
          <button type="button" className="btn-primary flex items-center gap-2 px-4 py-2 text-sm" disabled={busy} onClick={() => void add()}>{busy ? <Loader2 className="h-4 w-4 animate-spin" /> : <Upload className="h-4 w-4" />} Add files</button>
        </div>
      }
    >
      <ErrorLine>{error}</ErrorLine>
      {info && <p className="text-sm text-green-600">{info}</p>}
      <Card>
        <form className="flex gap-2" onSubmit={(e) => { e.preventDefault(); void search() }}>
          <input className={inputCls} placeholder="Search inside your documents" value={q} onChange={(e) => setQ(e.target.value)} />
          <button type="submit" className="btn-secondary flex items-center gap-1.5 px-4 text-sm"><Search className="h-4 w-4" /> Search</button>
        </form>
        {hits && (
          <ul className="mt-3 space-y-2">
            {hits.length === 0 && <li className="text-sm text-slate-500">No matches.</li>}
            {hits.map((h) => (
              <li key={h.chunkId} className="rounded-lg bg-slate-50 p-3 text-sm dark:bg-slate-800">
                <p className="mb-1 text-xs font-medium text-brand-600">{h.documentTitle}{h.page ? ` · p.${h.page}` : ''}{h.heading ? ` · ${h.heading}` : ''}</p>
                <p className="line-clamp-4 whitespace-pre-wrap">{h.text}</p>
              </li>
            ))}
          </ul>
        )}
      </Card>
      <div className="flex items-center gap-2">
        <button type="button" className="btn-ghost flex items-center gap-1.5 px-2 py-1 text-xs" onClick={() => setShowCfg((v) => !v)} aria-expanded={showCfg}><Settings2 className="h-3.5 w-3.5" /> Retrieval settings</button>
        {docs.some((d) => d.sourcePath) && <button type="button" className="btn-ghost flex items-center gap-1.5 px-2 py-1 text-xs" disabled={busy} onClick={() => void rescan()} title="Re-read indexed files from disk and update the ones that changed"><RefreshCw className="h-3.5 w-3.5" /> Re-scan files</button>}
      </div>
      {showCfg && cfg && (
        <Card className="space-y-3">
          <div className="grid grid-cols-2 gap-3 sm:grid-cols-4">
            <Field label="Passage size" hint="characters, 200-4000"><input className={inputCls} type="number" value={cfg.chunkSize} onChange={(e) => setCfg({ ...cfg, chunkSize: +e.target.value })} /></Field>
            <Field label="Overlap" hint="characters"><input className={inputCls} type="number" value={cfg.chunkOverlap} onChange={(e) => setCfg({ ...cfg, chunkOverlap: +e.target.value })} /></Field>
            <Field label="Passages per question" hint="1-20"><input className={inputCls} type="number" value={cfg.topK} onChange={(e) => setCfg({ ...cfg, topK: +e.target.value })} /></Field>
            <Field label="Max file size (MB)"><input className={inputCls} type="number" value={cfg.maxFileMb} onChange={(e) => setCfg({ ...cfg, maxFileMb: +e.target.value })} /></Field>
          </div>
          <Field label="Similarity threshold" hint="Only used with an embedding model. 0 = accept all, higher = stricter."><input className={inputCls} type="number" step="0.05" min="0" max="0.95" value={cfg.minScore} onChange={(e) => setCfg({ ...cfg, minScore: +e.target.value })} /></Field>
          <Field label="Folders to skip" hint="Comma-separated names, in addition to hidden folders, node_modules, target, dist, build, venv…"><input className={inputCls} value={cfg.ignoredDirs.join(', ')} onChange={(e) => setCfg({ ...cfg, ignoredDirs: e.target.value.split(',').map((x) => x.trim()).filter(Boolean) })} /></Field>
          <p className="text-xs text-slate-500">Passage settings apply to files added or re-scanned from now on. Re-add a file to re-index it with new sizes.</p>
          <div className="flex justify-end"><button type="button" className="btn-primary px-4 py-1.5 text-sm" onClick={() => void saveCfg(cfg)}>Save</button></div>
        </Card>
      )}
      {docs.length === 0 ? <Empty>No documents yet. PDF, Word, PowerPoint, Excel, HTML, text, Markdown, CSV, JSON and source code are supported.</Empty> : (
        <ul className="space-y-2">
          {docs.map((d) => (
            <li key={d.id} className="rounded-xl border border-slate-200 bg-white p-3 dark:border-slate-700 dark:bg-slate-900">
              <div className="flex items-center gap-3">
                <FileText className="h-5 w-5 text-brand-500" />
                <div className="min-w-0 flex-1">
                  <p className="truncate text-sm font-medium">{d.title}</p>
                  <p className="text-xs text-slate-500">{d.kind} · {fmtBytes(d.bytes)} · {d.chunkCount} passages</p>
                </div>
                <button type="button" className="btn-secondary flex items-center gap-1.5 px-3 py-1 text-sm" disabled={summarizing === d.id} onClick={() => void summarize(d)}>
                  {summarizing === d.id ? <Loader2 className="h-4 w-4 animate-spin" /> : <Sparkles className="h-4 w-4" />} Summarise
                </button>
                <button type="button" className="btn-ghost p-2 text-red-500" aria-label={`Remove ${d.title}`} onClick={() => confirm(`Remove “${d.title}” from the index? The original file is not touched.`) && void api.docDelete(d.id).then(load)}><Trash2 className="h-4 w-4" /></button>
              </div>
              {summary?.id === d.id && <div className="mt-3 rounded-lg bg-slate-50 p-3 dark:bg-slate-800"><MessageContent content={summary.text} /></div>}
            </li>
          ))}
        </ul>
      )}
    </Page>
  )
}
