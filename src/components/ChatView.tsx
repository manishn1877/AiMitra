import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { open as openFileDialog } from '@tauri-apps/plugin-dialog'
import { invoke } from '@tauri-apps/api/core'
import {
  AlertTriangle, ArrowDown, Bot, Brain, Check, ChevronLeft, ChevronRight, Download, FileText, GitBranch, ImagePlus, Mic, MicOff,
  Minimize2, Pencil, Plus, RefreshCw, Send, Square, User, Volume2, X, Zap,
} from 'lucide-react'
import { cn } from '../lib/utils'
import { api, type Memory, type PathItem, type Skill, type Source } from '../lib/api'
import { useChat } from '../hooks/useChat'
import { useVoice } from '../hooks/useVoice'
import { useConvStore } from '../lib/convStore'
import { useModelStore, providerNames } from '../lib/modelStore'
import { LOCAL_PROVIDER, parseRef } from '../lib/modelRef'
import { MessageContent } from './MessageContent'
import { CopyButton } from './CopyButton'
import { ModelPicker } from './ModelPicker'
import { ProjectChip } from './ProjectChip'
import { ProjectBar } from './ProjectBar'
import { ReplyFeedback } from './ReplyFeedback'
import { LotusLoader, ElapsedTimer } from './LotusLoader'
import { friendlyError } from '../lib/friendlyError'
import { dayNumber, pickStarters, pickTip } from '../lib/starterPrompts'
import { expandSlash, suggestSlash } from '../lib/slashCommands'
import { safeFileName, withProjectContext, type AttachedFile } from '../lib/chatTools'
import { collectProjectFiles } from '../lib/projectFiles'
import { fetchProjectContext } from '../lib/projectStore'
import { usePrefs } from '../lib/prefs'
import { canSpeak, speak, stopSpeaking, VOICE_LANGUAGES } from '../lib/voice'
import { contextUsage } from '../lib/contextMeter'
import { parseMessageParts, runnableLanguage } from '../lib/messageParts'
import { formatRunOutput, needsKeyboard, type RunOutput } from '../lib/chatTools'
import type { ModelInfo as LocalModel } from '../lib/models'

const MAX_ATTACHMENTS = 3
const MAX_IMAGE_BYTES = 6 * 1024 * 1024

interface Props {
  localModels: LocalModel[]
  loadingModel: string | null
  onLoadLocal: (id: string) => void
  onOpenConnections: () => void
  onOpenModels: () => void
}

function download(name: string, text: string, mime: string) {
  const url = URL.createObjectURL(new Blob([text], { type: mime }))
  const a = document.createElement('a')
  a.href = url
  a.download = name
  document.body.appendChild(a)
  a.click()
  a.remove()
  setTimeout(() => URL.revokeObjectURL(url), 1000)
}

export function ChatView({ localModels, loadingModel, onLoadLocal, onOpenConnections, onOpenModels }: Props) {
  const { path, activeId, conversations, personas, adopt, switchBranch, fork } = useConvStore()
  const { selected, providers } = useModelStore()
  const ref = parseRef(selected)
  const names = useMemo(() => providerNames(providers), [providers])
  const chat = useChat()
  const voiceLang = usePrefs((s) => s.voiceLang)
  const readAloud = usePrefs((s) => s.readAloud)
  const setReadAloud = usePrefs((s) => s.setReadAloud)
  const setVoiceLang = usePrefs((s) => s.setVoiceLang)
  const voiceAutoSend = usePrefs((s) => s.voiceAutoSend)
  const setVoiceAutoSend = usePrefs((s) => s.setVoiceAutoSend)
  const autoOpenEditor = usePrefs((s) => s.autoOpenEditor)
  const setAutoOpenEditor = usePrefs((s) => s.setAutoOpenEditor)
  const autoRunCode = usePrefs((s) => s.autoRunCode)
  const setAutoRunCode = usePrefs((s) => s.setAutoRunCode)
  const [skills, setSkills] = useState<Skill[]>([])
  const [localContext, setLocalContext] = useState<number | null>(null)

  const [input, setInput] = useState('')
  const [files, setFiles] = useState<AttachedFile[]>([])
  const [images, setImages] = useState<{ mime: string; base64: string; name: string }[]>([])
  const [personaId, setPersonaId] = useState<string | null>(null)
  const [useMemory, setUseMemory] = useState(true)
  const [useDocs, setUseDocs] = useState(true)
  const [plusOpen, setPlusOpen] = useState(false)
  const [editing, setEditing] = useState<{ id: string; text: string } | null>(null)
  const [pendingUser, setPendingUser] = useState<string | null>(null)
  const [suggested, setSuggested] = useState<Memory[]>([])
  const [notice, setNotice] = useState<string | null>(null)
  const [atBottom, setAtBottom] = useState(true)
  const scroller = useRef<HTMLDivElement>(null)
  const textarea = useRef<HTMLTextAreaElement>(null)
  useEffect(() => {
    const focus = () => textarea.current?.focus()
    window.addEventListener('aimitra:focus-composer', focus)
    return () => window.removeEventListener('aimitra:focus-composer', focus)
  }, [])

  const conversation = conversations.find((c) => c.id === activeId) ?? null
  const effectivePersona = conversation?.personaId ?? personaId
  const modelReady = !!ref
  const voice = useVoice((text) => {
    if (voiceAutoSend) void submitTextRef.current(text)
    else setInput((v) => (v ? `${v} ${text}` : text))
  }, voiceLang)
  const submitTextRef = useRef<(t: string) => Promise<void>>(async () => undefined)

  // The on-device model's window comes from Settings; remote models report their own (when known).
  useEffect(() => {
    invoke<{ contextLength?: number }>('get_settings')
      .then((st) => setLocalContext(st.contextLength && st.contextLength > 0 ? st.contextLength : null))
      .catch(() => setLocalContext(null))
  }, [ref?.model])
  const remoteContext = useModelStore.getState().all.find((g) => g.providerId === ref?.providerId)?.models.find((m) => m.id === ref?.model)?.contextLength
  const contextLimit = ref?.providerId === LOCAL_PROVIDER ? localContext : remoteContext ?? null

  // Scroll to the newest message unless the reader scrolled up.
  useEffect(() => {
    const el = scroller.current
    if (el && atBottom) el.scrollTop = el.scrollHeight
  }, [path, chat.streamingText, pendingUser, atBottom])

  useEffect(() => {
    api.skillList().then((r) => setSkills(r.skills.filter((k) => k.enabled && k.userInvocable))).catch(() => setSkills([]))
  }, [activeId, plusOpen])

  useEffect(() => {
    setEditing(null)
    setSuggested([])
    setNotice(null)
  }, [activeId])

  useEffect(() => {
    const ta = textarea.current
    if (!ta) return
    ta.style.height = 'auto'
    ta.style.height = `${Math.min(ta.scrollHeight, 220)}px`
  }, [input])

  /** Optional follow-ups on the first code block of a finished reply (settings in the + menu). */
  const afterReply = useCallback(
    async (conversationId: string, text: string) => {
      if (!autoOpenEditor && !autoRunCode) return
      const block = parseMessageParts(text).find((p) => p.type === 'code' && p.closed && p.code.trim())
      if (!block || block.type !== 'code') return
      const note = (content: string) => api.messageAppendNote(conversationId, content)
      if (autoOpenEditor) {
        try {
          await invoke('open_in_editor', { language: block.language, code: block.code })
        } catch (err) {
          await note(`Could not open VS Code: ${String(err)}`)
        }
      }
      const language = runnableLanguage(block.language)
      if (!autoRunCode || !language) return
      try {
        if (needsKeyboard(language, block.code)) {
          await invoke('run_in_terminal', { language, code: block.code })
          await note('This program asks for keyboard input, so it was opened in a separate terminal window.')
        } else {
          const output = await invoke<RunOutput>('run_code', { language, code: block.code })
          await note(formatRunOutput(language, output))
        }
      } catch (err) {
        await note(`Could not run the code: ${String(err)}`)
      }
      await useConvStore.getState().refreshPath()
    },
    [autoOpenEditor, autoRunCode],
  )

  const doSend = useCallback(
    async (opts: { content?: string; parentId?: string | null; asRoot?: boolean; regenerateOf?: string; skillNames?: string[]; attachments?: AttachedFile[]; images?: typeof images }) => {
      if (!ref) return
      const text = opts.content ?? ''
      setNotice(null)
      let override: string | null = null
      let references: string[] = []
      if (text && !opts.regenerateOf) {
        const found = await fetchProjectContext(text)
        if (found?.context) {
          override = withProjectContext(text, found.context)
          references = found.references
        }
      }
      if (opts.regenerateOf) {
        const last = path.find((m) => m.id === opts.regenerateOf)
        if (last) {
          const found = await fetchProjectContext(last.content)
          if (found?.context) override = withProjectContext(last.content, found.context)
        }
      }
      if (!opts.regenerateOf) setPendingUser(text)
      const result = await chat.send({
        conversationId: activeId,
        parentId: opts.parentId,
        asRoot: opts.asRoot,
        content: text,
        attachments: (opts.attachments ?? []).map((f) => ({ name: f.name, text: f.content })),
        images: (opts.images ?? []).map(({ mime, base64 }) => ({ mime, base64 })),
        providerId: ref.providerId,
        model: ref.model,
        personaId: effectivePersona,
        useMemory,
        documentIds: useDocs ? null : [],
        regenerateOf: opts.regenerateOf,
        skillNames: opts.skillNames,
        promptOverride: override,
      })
      setPendingUser(null)
      if (!result) return
      await adopt(result.conversationId)
      if (result.suggestedMemories.length) setSuggested((s) => [...s, ...result.suggestedMemories])
      if (references.length) setNotice(`Searched project files: ${references.join(', ')}`)
      if (readAloud && canSpeak()) speak(result.assistantMessage.content)
      void afterReply(result.conversationId, result.assistantMessage.content)
    },
    [ref, activeId, path, chat, effectivePersona, useMemory, useDocs, adopt, readAloud, afterReply],
  )

  const submit = () => submitText(input)

  const submitText = async (text: string) => {
    const raw = text.trim()
    if (!raw || chat.isGenerating || !modelReady) return
    stopSpeaking()
    // "/skill-name your request" applies that skill to this message only.
    const m = /^\/([a-z0-9-]+)(?:\s+([\s\S]*))?$/.exec(raw)
    const skill = m ? skills.find((k) => k.name === m[1]) : undefined
    if (skill && !(m?.[2] ?? '').trim()) {
      setNotice(`Add your request after /${skill.name}, for example “/${skill.name} review this function”.`)
      return
    }
    const expanded = skill ? (m?.[2] ?? '').trim() : (expandSlash(raw) ?? raw)
    const content = expanded
    const attachments = files
    const imgs = images
    setInput('')
    setFiles([])
    setImages([])
    await doSend({ content, attachments, images: imgs, skillNames: skill ? [skill.name] : undefined })
  }

  submitTextRef.current = submitText
  const slash = (() => {
    if (!input.startsWith('/') || input.includes(' ')) return []
    const q = input.slice(1).toLowerCase()
    const mine = skills.filter((k) => k.name.startsWith(q)).map((k) => ({ name: k.name, hint: `skill · ${k.description}` }))
    return [...suggestSlash(input), ...mine].slice(0, 8)
  })()

  const attachFile = async () => {
    setPlusOpen(false)
    if (files.length >= MAX_ATTACHMENTS) return setNotice(`You can attach up to ${MAX_ATTACHMENTS} files per message.`)
    try {
      const picked = await openFileDialog({ multiple: false, directory: false })
      if (typeof picked !== 'string') return
      const f = await invoke<AttachedFile>('read_text_file', { path: picked })
      setFiles((x) => [...x, f])
    } catch (err) {
      setNotice(friendlyError(String(err)).hint)
    }
  }

  const attachImage = async () => {
    setPlusOpen(false)
    try {
      const picked = await openFileDialog({ multiple: false, directory: false, filters: [{ name: 'Images', extensions: ['png', 'jpg', 'jpeg', 'webp', 'gif'] }] })
      if (typeof picked !== 'string') return
      const { convertFileSrc } = await import('@tauri-apps/api/core')
      const blob = await (await fetch(convertFileSrc(picked))).blob()
      if (blob.size > MAX_IMAGE_BYTES) return setNotice('That image is larger than 6 MB.')
      const base64 = await new Promise<string>((resolve, reject) => {
        const r = new FileReader()
        r.onload = () => resolve(String(r.result).split(',')[1] ?? '')
        r.onerror = () => reject(r.error)
        r.readAsDataURL(blob)
      })
      setImages((x) => [...x, { mime: blob.type || 'image/png', base64, name: picked.split(/[\\/]/).pop() ?? 'image' }])
    } catch (err) {
      setNotice(`Could not read the image: ${String(err)}`)
    }
  }

  const exportChat = async (format: 'markdown' | 'json') => {
    if (!activeId) return
    const text = await api.convExport(activeId, format)
    const base = safeFileName(conversation?.title ?? 'chat').replace(/\.md$/, '')
    download(format === 'json' ? `${base}.json` : `${base}.md`, text, format === 'json' ? 'application/json' : 'text/markdown')
  }

  const compact = async () => {
    if (!activeId || !ref) return
    try {
      await api.convCompact(activeId, ref.providerId, ref.model)
      await useConvStore.getState().refresh()
      setNotice('Older messages were summarised. They stay in the chat and in exports; the model sees the summary instead.')
    } catch (err) {
      setNotice(friendlyError(String(err)).hint)
    }
  }

  const lastIdx = path.length - 1
  const empty = path.length === 0 && !pendingUser
  const starters = useMemo(() => pickStarters(dayNumber()), [])
  const err = chat.error ? friendlyError(chat.error) : null

  return (
    <div className="flex h-full min-h-0 flex-1 flex-col">
      {/* Header */}
      <div className="flex flex-wrap items-center gap-2 border-b border-slate-200 px-4 py-2.5 dark:border-slate-700">
        <select
          value={effectivePersona ?? ''}
          onChange={(e) => {
            const v = e.target.value || null
            setPersonaId(v)
            if (activeId) void api.convSetPersona(activeId, v).then(() => useConvStore.getState().refresh())
          }}
          className="rounded-xl border border-slate-200 bg-white px-2.5 py-1.5 text-sm dark:border-slate-700 dark:bg-slate-800"
          aria-label="Persona"
        >
          <option value="">Default assistant</option>
          {personas.map((p) => (
            <option key={p.id} value={p.id}>{p.name}</option>
          ))}
        </select>
        <div className="flex-1" />
        <ProjectChip />
        {activeId && (
          <>
            <button type="button" className="btn-ghost p-2" title="Summarise older messages to save context" onClick={() => void compact()}>
              <Minimize2 className="h-4 w-4" />
            </button>
            <button type="button" className="btn-ghost p-2" title="Export as Markdown" onClick={() => void exportChat('markdown')}>
              <Download className="h-4 w-4" />
            </button>
            <button type="button" className="btn-ghost px-2 py-1 text-xs" title="Export as JSON" onClick={() => void exportChat('json')}>JSON</button>
          </>
        )}
      </div>

      {/* Messages */}
      <div
        ref={scroller}
        onScroll={(e) => {
          const el = e.currentTarget
          setAtBottom(el.scrollHeight - el.scrollTop - el.clientHeight < 80)
        }}
        className="relative flex-1 overflow-y-auto"
      >
        <div className="mx-auto w-full max-w-3xl space-y-6 px-4 py-6">
          {empty && (
            <div className="flex flex-col items-center py-16 text-center animate-fade-in">
              <LotusLoader size={56} animate={false} />
              <h1 className="mt-4 text-2xl font-semibold">How can I help?</h1>
              <p className="mt-1 text-sm text-slate-500">{modelReady ? pickTip(dayNumber()) : 'Pick a model in the message box, download one, or connect a provider.'}</p>
              {!modelReady && (
                <div className="mt-5 flex flex-wrap justify-center gap-2">
                  <button type="button" className="btn-primary px-4 py-2 text-sm" onClick={onOpenModels}>Get a local model</button>
                  <button type="button" className="btn-secondary px-4 py-2 text-sm" onClick={onOpenConnections}>Connect a provider</button>
                </div>
              )}
              {modelReady && (
                <div className="mt-6 grid w-full gap-2 sm:grid-cols-2">
                  {starters.map((s) => (
                    <button key={s} type="button" onClick={() => setInput(s)} className="rounded-xl border border-slate-200 p-3 text-left text-sm transition hover:border-brand-400 hover:bg-brand-50/50 dark:border-slate-700 dark:hover:bg-slate-800">
                      {s}
                    </button>
                  ))}
                </div>
              )}
            </div>
          )}

          {path.map((m, i) => (
            <MessageRow
              key={m.id}
              m={m}
              isLast={i === lastIdx}
              busy={chat.isGenerating}
              editing={editing?.id === m.id ? editing.text : null}
              onEditChange={(t) => setEditing({ id: m.id, text: t })}
              onStartEdit={() => setEditing({ id: m.id, text: m.content })}
              onCancelEdit={() => setEditing(null)}
              onSubmitEdit={() => {
                if (!editing || !editing.text.trim()) return
                const text = editing.text.trim()
                setEditing(null)
                void doSend({ content: text, parentId: m.parentId, asRoot: !m.parentId })
              }}
              onRegenerate={() => m.parentId && void doSend({ regenerateOf: m.parentId })}
              onBranch={(id) => void switchBranch(id)}
              onFork={() => void fork(m.id)}
              question={i > 0 ? path[i - 1].content : undefined}
              providerName={names[(m.meta.providerId as string) ?? ''] ?? ''}
            />
          ))}

          {pendingUser !== null && (
            <div className="flex justify-end">
              <div className="max-w-[85%] whitespace-pre-wrap rounded-2xl rounded-br-md bg-brand-600 px-4 py-2.5 text-sm text-white">{pendingUser}</div>
            </div>
          )}
          {chat.isGenerating && (
            <div className="flex gap-3">
              <Avatar assistant />
              <div className="min-w-0 flex-1">
                {chat.streamingText ? <MessageContent content={chat.streamingText} /> : (
                  <div className="flex items-center gap-2 text-sm text-slate-500"><LotusLoader size={20} /> Thinking… <ElapsedTimer /></div>
                )}
              </div>
            </div>
          )}

          {err && (
            <div className="flex items-start gap-3 rounded-xl border border-red-200 bg-red-50 p-3 text-sm text-red-800 dark:border-red-900 dark:bg-red-950/40 dark:text-red-200" role="alert">
              <AlertTriangle className="mt-0.5 h-4 w-4 flex-shrink-0" />
              <div className="flex-1"><p className="font-medium">{err.title}</p><p>{err.hint}</p></div>
              <button type="button" onClick={chat.clearError} aria-label="Dismiss"><X className="h-4 w-4" /></button>
            </div>
          )}
          {suggested.length > 0 && <SuggestedMemories items={suggested} onDone={(id) => setSuggested((s) => s.filter((x) => x.id !== id))} />}
          {notice && <p className="text-center text-xs text-slate-500">{notice}</p>}
        </div>
        {!atBottom && (
          <button type="button" onClick={() => setAtBottom(true)} className="sticky bottom-3 left-full mr-4 rounded-full bg-white p-2 shadow-lg ring-1 ring-slate-200 dark:bg-slate-800 dark:ring-slate-700" aria-label="Scroll to latest">
            <ArrowDown className="h-4 w-4" />
          </button>
        )}
      </div>

      {/* Composer */}
      <div className="border-t border-slate-200 px-4 pb-4 pt-3 dark:border-slate-700">
        <div className="relative mx-auto max-w-3xl">
          {slash.length > 0 && (
            <div className="absolute bottom-full mb-2 w-full overflow-hidden rounded-xl border border-slate-200 bg-white shadow-lg dark:border-slate-700 dark:bg-slate-900">
              {slash.map((c) => (
                <button key={c.name} type="button" onClick={() => { setInput(`/${c.name} `); textarea.current?.focus() }} className="flex w-full items-center gap-3 px-3 py-2 text-left text-sm hover:bg-slate-100 dark:hover:bg-slate-800">
                  <Zap className="h-3.5 w-3.5 text-brand-500" /><span className="font-medium">/{c.name}</span><span className="text-slate-500">{c.hint}</span>
                </button>
              ))}
            </div>
          )}
          {contextLimit && (() => {
            const usage = contextUsage([...path.map((m) => m.content), input], contextLimit)
            if (usage.fraction < 0.5) return null
            return (
              <p className={cn('mb-1.5 text-xs', usage.level === 'ok' ? 'text-slate-500' : 'text-amber-600')} title="Rough estimate (about 4 characters per token).">
                Chat size ≈ {usage.used} / {usage.limit} tokens
                {usage.level !== 'ok' && ' — the oldest messages will be left out. Use “Summarise older messages” (top right) or start a new chat.'}
              </p>
            )
          })()}
          {(files.length > 0 || images.length > 0) && (
            <div className="mb-2 flex flex-wrap gap-2">
              {files.map((f, i) => (
                <Chip key={f.name + i} icon={<FileText className="h-3.5 w-3.5" />} label={f.name + (f.truncated ? ' (shortened)' : '')} onRemove={() => setFiles((x) => x.filter((_, j) => j !== i))} />
              ))}
              {images.map((f, i) => (
                <Chip key={f.name + i} icon={<ImagePlus className="h-3.5 w-3.5" />} label={f.name} onRemove={() => setImages((x) => x.filter((_, j) => j !== i))} />
              ))}
            </div>
          )}
          <div className="flex flex-wrap items-end gap-2 rounded-2xl border border-slate-300 bg-white p-2 shadow-sm focus-within:border-brand-500 focus-within:ring-2 focus-within:ring-brand-500/20 dark:border-slate-600 dark:bg-slate-800">
            <div className="order-last w-full">
              <ModelPicker up localModels={localModels} loadingModel={loadingModel} onLoadLocal={onLoadLocal} onOpenConnections={onOpenConnections} />
            </div>
            <div className="relative">
              <button type="button" onClick={() => setPlusOpen((o) => !o)} className="btn-ghost p-2" aria-label="Add to message" aria-expanded={plusOpen}>
                <Plus className="h-5 w-5" />
              </button>
              {plusOpen && (
                <div className="absolute bottom-full left-0 z-30 mb-2 w-72 animate-fade-in rounded-xl border border-slate-200 bg-white p-1.5 shadow-xl dark:border-slate-700 dark:bg-slate-900">
                  <MenuItem icon={<FileText className="h-4 w-4" />} label="Attach a text or code file" onClick={() => void attachFile()} />
                  <MenuItem icon={<ImagePlus className="h-4 w-4" />} label="Attach an image" onClick={() => void attachImage()} />
                  <Toggle label="Use my memory" checked={useMemory} onChange={setUseMemory} icon={<Brain className="h-4 w-4" />} />
                  <Toggle label="Search my documents" checked={useDocs} onChange={setUseDocs} icon={<FileText className="h-4 w-4" />} />
                  <p className="px-2.5 pb-1 pt-2 text-[11px] font-semibold uppercase tracking-wide text-slate-400">After each reply</p>
                  <Toggle label="Open code in VS Code" checked={autoOpenEditor} onChange={setAutoOpenEditor} icon={<Zap className="h-4 w-4" />} />
                  <Toggle
                    label="Run Python / JS code"
                    checked={autoRunCode}
                    onChange={(v) => {
                      if (v && !window.confirm('AiMitra will run the Python or JavaScript code from each reply on your computer, with your own permissions (it is not sandboxed), and show the output in the chat. AI-written code can be wrong or harmful. Turn this on only if you accept that. Continue?')) return
                      setAutoRunCode(v)
                    }}
                    icon={<Zap className="h-4 w-4" />}
                  />
                  {canSpeak() && <Toggle label="Read replies aloud" checked={readAloud} onChange={(v) => { setReadAloud(v); if (!v) stopSpeaking() }} icon={<Volume2 className="h-4 w-4" />} />}
                  {voice.supported && <Toggle label="Send voice messages automatically" checked={voiceAutoSend} onChange={setVoiceAutoSend} icon={<Mic className="h-4 w-4" />} />}
                  <label className="flex items-center gap-2 px-2.5 py-2 text-sm"><Mic className="h-4 w-4" /><span className="flex-1">Voice language</span>
                    <select value={voiceLang} onChange={(e) => setVoiceLang(e.target.value)} className="max-w-[8rem] rounded border border-slate-200 bg-white px-1 py-0.5 text-xs dark:border-slate-700 dark:bg-slate-800" aria-label="Voice typing language">
                      {VOICE_LANGUAGES.map((l) => <option key={l.code} value={l.code}>{l.label}</option>)}
                    </select>
                  </label>
                </div>
              )}
            </div>
            <textarea
              ref={textarea}
              value={input}
              onChange={(e) => setInput(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === 'Enter' && !e.shiftKey && !e.nativeEvent.isComposing) {
                  e.preventDefault()
                  void submit()
                }
              }}
              rows={1}
              placeholder={modelReady ? 'Message AiMitra…  (Enter to send, Shift+Enter for a new line, / for commands)' : 'Choose a model to start'}
              className="max-h-56 min-h-[2.5rem] flex-1 resize-none bg-transparent px-1 py-2 text-sm outline-none placeholder:text-slate-400"
              aria-label="Message"
            />
            {voice.supported && (
              <button type="button" onClick={voice.listening ? voice.stop : voice.start} className={cn('btn-ghost p-2', voice.listening && 'text-red-500')} aria-label={voice.listening ? 'Stop dictation' : 'Dictate'}>
                {voice.listening ? <MicOff className="h-5 w-5" /> : <Mic className="h-5 w-5" />}
              </button>
            )}
            {chat.isGenerating ? (
              <button type="button" onClick={chat.stop} className="rounded-xl bg-slate-800 p-2.5 text-white dark:bg-slate-100 dark:text-slate-900" aria-label="Stop"><Square className="h-4 w-4" /></button>
            ) : (
              <button type="button" onClick={() => void submit()} disabled={!input.trim() || !modelReady} className="rounded-xl bg-brand-600 p-2.5 text-white transition hover:bg-brand-700 disabled:opacity-40" aria-label="Send"><Send className="h-4 w-4" /></button>
            )}
          </div>
          {ref && ref.providerId !== LOCAL_PROVIDER && (
            <p className="mt-1.5 text-center text-[11px] text-slate-400">Messages go to {names[ref.providerId] ?? ref.providerId}. Choose an on-device model to keep everything on this computer.</p>
          )}
        </div>
      </div>
    </div>
  )
}

function Avatar({ assistant }: { assistant?: boolean }) {
  return (
    <div className={cn('flex h-8 w-8 flex-shrink-0 items-center justify-center rounded-full', assistant ? 'bg-brand-100 text-brand-700 dark:bg-brand-900/40 dark:text-brand-300' : 'bg-slate-200 dark:bg-slate-700')}>
      {assistant ? <Bot className="h-4 w-4" /> : <User className="h-4 w-4" />}
    </div>
  )
}

function Chip({ icon, label, onRemove }: { icon: React.ReactNode; label: string; onRemove: () => void }) {
  return (
    <span className="flex items-center gap-1.5 rounded-full bg-slate-100 px-2.5 py-1 text-xs dark:bg-slate-800">
      {icon}<span className="max-w-[12rem] truncate">{label}</span>
      <button type="button" onClick={onRemove} aria-label={`Remove ${label}`}><X className="h-3 w-3" /></button>
    </span>
  )
}

function MenuItem({ icon, label, onClick }: { icon: React.ReactNode; label: string; onClick: () => void }) {
  return (
    <button type="button" onClick={onClick} className="flex w-full items-center gap-2 rounded-lg px-2.5 py-2 text-left text-sm hover:bg-slate-100 dark:hover:bg-slate-800">{icon}{label}</button>
  )
}

function Toggle({ label, checked, onChange, icon }: { label: string; checked: boolean; onChange: (v: boolean) => void; icon: React.ReactNode }) {
  return (
    <label className="flex cursor-pointer items-center gap-2 rounded-lg px-2.5 py-2 text-sm hover:bg-slate-100 dark:hover:bg-slate-800">
      {icon}<span className="flex-1">{label}</span>
      <input type="checkbox" checked={checked} onChange={(e) => onChange(e.target.checked)} className="h-4 w-4 accent-brand-600" />
    </label>
  )
}

function SourceChips({ sources }: { sources: Source[] }) {
  const [open, setOpen] = useState<number | null>(null)
  if (sources.length === 0) return null
  const cur = sources.find((s) => s.id === open)
  return (
    <div className="mt-2">
      <div className="flex flex-wrap gap-1.5">
        {sources.map((s) => (
          <button key={s.id} type="button" onClick={() => setOpen(open === s.id ? null : s.id)} className={cn('flex items-center gap-1 rounded-full border px-2 py-0.5 text-xs transition', open === s.id ? 'border-brand-500 bg-brand-50 dark:bg-brand-900/30' : 'border-slate-200 hover:border-brand-400 dark:border-slate-700')}>
            <span className="font-semibold text-brand-600">[{s.id}]</span><span className="max-w-[14rem] truncate">{s.title}{s.page ? ` · p.${s.page}` : ''}</span>
          </button>
        ))}
      </div>
      {cur && <blockquote className="mt-2 rounded-lg border-l-2 border-brand-500 bg-slate-50 p-2 text-xs text-slate-600 dark:bg-slate-800 dark:text-slate-300">{cur.snippet}</blockquote>}
    </div>
  )
}

interface RowProps {
  m: PathItem
  isLast: boolean
  busy: boolean
  editing: string | null
  question?: string
  providerName: string
  onEditChange: (t: string) => void
  onStartEdit: () => void
  onCancelEdit: () => void
  onSubmitEdit: () => void
  onRegenerate: () => void
  onBranch: (id: string) => void
  onFork: () => void
}

function MessageRow({ m, isLast, busy, editing, question, providerName, onEditChange, onStartEdit, onCancelEdit, onSubmitEdit, onRegenerate, onBranch, onFork }: RowProps) {
  const isUser = m.role === 'user'
  const files = collectProjectFiles(m.content)
  const sources = (m.meta.sources ?? []) as Source[]
  const attachments = m.meta.attachments ?? []
  const timing = m.meta.timing
  return (
    <div className={cn('group flex gap-3', isUser && 'flex-row-reverse')}>
      <Avatar assistant={!isUser} />
      <div className={cn('min-w-0', isUser ? 'max-w-[85%]' : 'flex-1')}>
        {editing !== null ? (
          <div className="space-y-2">
            <textarea value={editing} onChange={(e) => onEditChange(e.target.value)} rows={Math.min(10, editing.split('\n').length + 1)} className="w-full resize-y rounded-xl border border-brand-500 bg-white p-3 text-sm outline-none dark:bg-slate-800" autoFocus aria-label="Edit message" />
            <div className="flex justify-end gap-2">
              <button type="button" className="btn-ghost px-3 py-1 text-sm" onClick={onCancelEdit}>Cancel</button>
              <button type="button" className="btn-primary px-3 py-1 text-sm" onClick={onSubmitEdit}>Send as new branch</button>
            </div>
          </div>
        ) : isUser ? (
          <div className="rounded-2xl rounded-tr-md bg-brand-600 px-4 py-2.5 text-sm text-white">
            <p className="whitespace-pre-wrap break-words">{m.content}</p>
            {attachments.length > 0 && <p className="mt-1 text-xs opacity-80">📎 {attachments.map((a) => a.name).join(', ')}</p>}
          </div>
        ) : (
          <>
            <MessageContent content={m.content} />
            {files.length > 1 && <ProjectBar files={files} title="project" />}
            <SourceChips sources={sources} />
          </>
        )}

        <div className={cn('mt-1.5 flex flex-wrap items-center gap-1 text-xs text-slate-500', isUser && 'justify-end')}>
          {m.siblingIds.length > 1 && (
            <span className="mr-1 flex items-center gap-0.5 rounded-full bg-slate-100 px-1 dark:bg-slate-800" aria-label="Versions of this message">
              <button type="button" disabled={m.siblingIndex === 0} onClick={() => onBranch(m.siblingIds[m.siblingIndex - 1])} className="p-1 disabled:opacity-30" aria-label="Previous version"><ChevronLeft className="h-3.5 w-3.5" /></button>
              <span className="tabular-nums">{m.siblingIndex + 1}/{m.siblingIds.length}</span>
              <button type="button" disabled={m.siblingIndex === m.siblingIds.length - 1} onClick={() => onBranch(m.siblingIds[m.siblingIndex + 1])} className="p-1 disabled:opacity-30" aria-label="Next version"><ChevronRight className="h-3.5 w-3.5" /></button>
            </span>
          )}
          <span className="flex items-center gap-1 opacity-0 transition group-hover:opacity-100 focus-within:opacity-100">
            <CopyButton text={m.content} label="Copy" />
            {isUser && !busy && <button type="button" className="btn-ghost p-1.5" onClick={onStartEdit} title="Edit and resend"><Pencil className="h-3.5 w-3.5" /></button>}
            {!isUser && !busy && m.parentId && <button type="button" className="btn-ghost p-1.5" onClick={onRegenerate} title="Regenerate"><RefreshCw className="h-3.5 w-3.5" /></button>}
            {!isUser && <button type="button" className="btn-ghost p-1.5" onClick={onFork} title="Branch into a new chat from here"><GitBranch className="h-3.5 w-3.5" /></button>}
            {!isUser && canSpeak() && <button type="button" className="btn-ghost p-1.5" onClick={() => { stopSpeaking(); speak(m.content) }} title="Read aloud"><Volume2 className="h-3.5 w-3.5" /></button>}
          </span>
          {!isUser && (
            <span className="ml-1 text-[11px] text-slate-400">
              {[m.model, providerName && providerName !== 'On this computer' ? providerName : null, timing?.tokensPerSecond ? `${timing.tokensPerSecond.toFixed(1)} tok/s` : null, timing?.firstTokenMs ? `first token ${(timing.firstTokenMs / 1000).toFixed(1)} s` : null, timing?.retries ? `retried ${timing.retries}×` : null, m.meta.stopped ? 'stopped' : null].filter(Boolean).join(' · ')}
            </span>
          )}
          {!isUser && isLast && !busy && <ReplyFeedback messageId={m.id} reply={m.content} question={question} model={m.model ?? ''} />}
        </div>
      </div>
    </div>
  )
}

function SuggestedMemories({ items, onDone }: { items: Memory[]; onDone: (id: string) => void }) {
  return (
    <div className="rounded-xl border border-brand-200 bg-brand-50 p-3 text-sm dark:border-brand-900 dark:bg-brand-950/40">
      <p className="mb-2 flex items-center gap-2 font-medium"><Brain className="h-4 w-4" /> Remember this?</p>
      <ul className="space-y-1.5">
        {items.map((m) => (
          <li key={m.id} className="flex items-center gap-2">
            <span className="flex-1">{m.content}</span>
            <button type="button" className="btn-ghost p-1.5 text-green-600" title="Save to memory" onClick={() => void api.memoryApprove(m.id).then(() => onDone(m.id))}><Check className="h-4 w-4" /></button>
            <button type="button" className="btn-ghost p-1.5" title="Dismiss" onClick={() => void api.memoryReject(m.id).then(() => onDone(m.id))}><X className="h-4 w-4" /></button>
          </li>
        ))}
      </ul>
    </div>
  )
}
