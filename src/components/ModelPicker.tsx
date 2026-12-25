import { useEffect, useMemo, useRef, useState } from 'react'
import { Check, ChevronDown, Cloud, Cpu, Loader2, RefreshCw, Settings2 } from 'lucide-react'
import { cn } from '../lib/utils'
import { groupModels, LOCAL_PROVIDER, modelLabel, parseRef } from '../lib/modelRef'
import { providerNames, useModelStore } from '../lib/modelStore'
import type { ModelInfo as LocalModel } from '../lib/models'

interface Props {
  /** Downloaded on-device models; choosing one loads it into the engine. */
  localModels: LocalModel[]
  loadingModel: string | null
  onLoadLocal: (id: string) => void
  onOpenConnections: () => void
  align?: 'left' | 'right'
  /** Open above the button, for use at the bottom of the screen. */
  up?: boolean
}

/** The model menu shared by the chat header and the compare page: every provider in one list. */
export function ModelPicker({ localModels, loadingModel, onLoadLocal, onOpenConnections, align = 'left', up = false }: Props) {
  const { all, providers, selected, select, refresh, loading } = useModelStore()
  const [open, setOpen] = useState(false)
  const box = useRef<HTMLDivElement>(null)
  const names = useMemo(() => providerNames(providers), [providers])
  const groups = useMemo(() => groupModels(all.filter((g) => g.providerId !== LOCAL_PROVIDER), names), [all, names])
  const cur = parseRef(selected)
  const localLoaded = all.find((g) => g.providerId === LOCAL_PROVIDER)?.models[0]?.id

  useEffect(() => {
    if (!open) return
    const close = (e: MouseEvent) => {
      if (box.current && !box.current.contains(e.target as Node)) setOpen(false)
    }
    const esc = (e: KeyboardEvent) => e.key === 'Escape' && setOpen(false)
    document.addEventListener('mousedown', close)
    document.addEventListener('keydown', esc)
    return () => {
      document.removeEventListener('mousedown', close)
      document.removeEventListener('keydown', esc)
    }
  }, [open])

  const label = loadingModel ? 'Loading model…' : modelLabel(cur, names)

  return (
    <div className="relative" ref={box}>
      <button
        type="button"
        onClick={() => setOpen((o) => !o)}
        className="flex max-w-[22rem] items-center gap-2 rounded-xl border border-slate-200 bg-white px-3 py-1.5 text-sm font-medium text-slate-800 shadow-sm transition hover:border-brand-400 dark:border-slate-700 dark:bg-slate-800 dark:text-slate-100"
        aria-haspopup="listbox"
        aria-expanded={open}
      >
        {loadingModel ? <Loader2 className="h-4 w-4 animate-spin text-brand-500" /> : cur?.providerId === LOCAL_PROVIDER ? <Cpu className="h-4 w-4 text-emerald-500" /> : <Cloud className="h-4 w-4 text-brand-500" />}
        <span className="truncate">{label}</span>
        <ChevronDown className="h-4 w-4 flex-shrink-0 opacity-60" />
      </button>
      {open && (
        <div
          className={cn(
            'absolute z-40 max-h-[60vh] w-80 animate-fade-in overflow-y-auto rounded-2xl border border-slate-200 bg-white p-2 shadow-xl dark:border-slate-700 dark:bg-slate-900',
            align === 'right' ? 'right-0' : 'left-0',
            up ? 'bottom-full mb-2' : 'mt-2',
          )}
          role="listbox"
        >
          <Section title="On this computer" icon={<Cpu className="h-3.5 w-3.5" />}>
            {localModels.length === 0 && <Empty>No downloaded models yet.</Empty>}
            {localModels.map((m) => (
              <Row
                key={m.id}
                active={cur?.providerId === LOCAL_PROVIDER && localLoaded === m.id}
                busy={loadingModel === m.id}
                onClick={() => {
                  onLoadLocal(m.id)
                  setOpen(false)
                }}
                title={m.name}
                hint={localLoaded === m.id ? 'loaded' : 'tap to load'}
              />
            ))}
          </Section>
          {groups.map((g) => (
            <Section key={g.providerId} title={g.providerName} icon={<Cloud className="h-3.5 w-3.5" />}>
              {g.error && <Empty tone="error">{g.error}</Empty>}
              {g.models.map((m) => (
                <Row
                  key={m.id}
                  active={cur?.providerId === g.providerId && cur.model === m.id}
                  onClick={() => {
                    select({ providerId: g.providerId, model: m.id })
                    setOpen(false)
                  }}
                  title={m.name}
                  hint={hint(m)}
                />
              ))}
            </Section>
          ))}
          <div className="mt-1 flex items-center justify-between border-t border-slate-200 px-1 pt-2 dark:border-slate-700">
            <button type="button" onClick={() => void refresh()} className="btn-ghost flex items-center gap-1.5 px-2 py-1 text-xs">
              <RefreshCw className={cn('h-3.5 w-3.5', loading && 'animate-spin')} /> Refresh
            </button>
            <button
              type="button"
              onClick={() => {
                setOpen(false)
                onOpenConnections()
              }}
              className="btn-ghost flex items-center gap-1.5 px-2 py-1 text-xs"
            >
              <Settings2 className="h-3.5 w-3.5" /> Connections
            </button>
          </div>
        </div>
      )}
    </div>
  )
}

function hint(m: ModelInfo): string | undefined {
  const bits: string[] = []
  if (m.supportsVision) bits.push('vision')
  if (m.contextLength) bits.push(`${Math.round(m.contextLength / 1000)}k ctx`)
  return bits.join(' · ') || undefined
}
type ModelInfo = import('../lib/api').ModelInfo

function Section({ title, icon, children }: { title: string; icon: React.ReactNode; children: React.ReactNode }) {
  return (
    <div className="mb-1">
      <div className="flex items-center gap-1.5 px-2 pb-1 pt-2 text-[11px] font-semibold uppercase tracking-wide text-slate-500 dark:text-slate-400">
        {icon}
        {title}
      </div>
      {children}
    </div>
  )
}

function Empty({ children, tone }: { children: React.ReactNode; tone?: 'error' }) {
  return <p className={cn('px-2 py-1 text-xs', tone === 'error' ? 'text-red-500' : 'text-slate-500')}>{children}</p>
}

function Row({ title, hint, active, busy, onClick }: { title: string; hint?: string; active: boolean; busy?: boolean; onClick: () => void }) {
  return (
    <button
      type="button"
      role="option"
      aria-selected={active}
      onClick={onClick}
      className={cn(
        'flex w-full items-center gap-2 rounded-lg px-2 py-1.5 text-left text-sm transition',
        active ? 'bg-brand-50 text-brand-700 dark:bg-brand-900/30 dark:text-brand-300' : 'hover:bg-slate-100 dark:hover:bg-slate-800',
      )}
    >
      <span className="min-w-0 flex-1 truncate">{title}</span>
      {hint && <span className="text-[11px] text-slate-400">{hint}</span>}
      {busy ? <Loader2 className="h-4 w-4 animate-spin" /> : active ? <Check className="h-4 w-4" /> : null}
    </button>
  )
}
