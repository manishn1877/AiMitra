import { useState, useRef, useEffect, useCallback } from 'react'
import { Send, X, Bot, User, Zap, Paperclip, RefreshCw, Loader2, AlertTriangle } from 'lucide-react'
import { invoke } from '@tauri-apps/api/core'
import { open as openFileDialog } from '@tauri-apps/plugin-dialog'
import { cn } from '../lib/utils'
import { useChat, type ChatTurn } from '../hooks/useChat'
import { useChatStore, type ChatMessage } from '../lib/chatStore'
import { MessageContent } from './MessageContent'
import { ProjectBar } from './ProjectBar'
import { LivePreview } from './LivePreview'
import { buildPreviewHtml, collectProjectFiles } from '../lib/projectFiles'
import { CopyButton } from './CopyButton'
import { friendlyError } from '../lib/friendlyError'
import { dayNumber, pickStarters, pickTip } from '../lib/starterPrompts'
import { contextUsage } from '../lib/contextMeter'
import { expandSlash, suggestSlash } from '../lib/slashCommands'
import { buildPrompt, formatRunOutput, needsKeyboard, ramFit, referencesFooter, withProjectContext, type AttachedFile, type RunOutput } from '../lib/chatTools'
import { parseMessageParts, runnableLanguage } from '../lib/messageParts'
import { usePrefs } from '../lib/prefs'
import { fetchProjectContext, useProjectStore } from '../lib/projectStore'
import { ProjectChip } from './ProjectChip'
import type { ModelInfo } from '../lib/models'

const EMPTY_MESSAGES: ChatMessage[] = []

const MAX_ATTACHMENTS = 3

/** The Save / Open in VS Code / Run bar, shown under replies that contain several files. */
function MessageProject({ content, title }: { content: string; title: string }) {
  const files = collectProjectFiles(content)
  return files.length > 0 ? <ProjectBar files={files} title={title} /> : null
}

interface ChatPanelProps {
  /** Models that are downloaded and can be switched to. */
  models: ModelInfo[]
  currentModel: string
  /** Id of the model that is being loaded right now, if any. */
  loadingModel: string | null
  onModelChange: (modelId: string) => void
  onOpenModels: () => void
  totalRamGB: number
}

export function ChatPanel({
  models,
  currentModel,
  loadingModel,
  onModelChange,
  onOpenModels,
  totalRamGB,
}: ChatPanelProps) {
  const messages = useChatStore(
    (s) => s.conversations.find((c) => c.id === s.activeId)?.messages ?? EMPTY_MESSAGES,
  )
  const addMessage = useChatStore((s) => s.addMessage)
  const dropLastAssistant = useChatStore((s) => s.dropLastAssistant)
  const autoOpenEditor = usePrefs((s) => s.autoOpenEditor)
  const autoRunCode = usePrefs((s) => s.autoRunCode)
  const setAutoOpenEditor = usePrefs((s) => s.setAutoOpenEditor)
  const setAutoRunCode = usePrefs((s) => s.setAutoRunCode)
  const [input, setInput] = useState('')
  const [attachments, setAttachments] = useState<AttachedFile[]>([])
  const [attachError, setAttachError] = useState<string | null>(null)
  const [previewDismissed, setPreviewDismissed] = useState(false)
  const [contextLimit, setContextLimit] = useState(4096)
  const [showErrorDetails, setShowErrorDetails] = useState(false)
  const chatTitle = useChatStore((s) => s.conversations.find((c) => c.id === s.activeId)?.title ?? 'project')

  useEffect(() => {
    invoke<{ contextLength?: number }>('get_settings')
      .then((settings) => {
        if (settings.contextLength && settings.contextLength > 0) setContextLimit(settings.contextLength)
      })
      .catch(() => undefined)
  }, [currentModel])

  const messagesEndRef = useRef<HTMLDivElement>(null)
  const textareaRef = useRef<HTMLTextAreaElement>(null)
  const { send, stop, isGenerating, streamingText: currentResponse, error } = useChat()

  // The web page being written (while streaming) or the last finished reply that has one.
  const lastReply = [...messages].reverse().find((m) => m.role === 'assistant')?.content ?? ''
  const previewHtml = buildPreviewHtml(
    isGenerating
      ? collectProjectFiles(currentResponse, { live: true })
      : collectProjectFiles(lastReply),
  )

  const scrollToBottom = useCallback(() => {
    messagesEndRef.current?.scrollIntoView({ behavior: 'smooth' })
  }, [])

  useEffect(() => {
    scrollToBottom()
  }, [messages, currentResponse, scrollToBottom])

  const modelReady = Boolean(currentModel) && !loadingModel

  // Re-open the remembered project folder once when the chat first appears.
  const restoreProject = useProjectStore((s) => s.restore)
  useEffect(() => {
    void restoreProject()
  }, [restoreProject])

  /** Sends the conversation; `question` is the newest user text, used to look up project code. */
  const runReply = async (conversationId: string, turns: ChatTurn[]) => {
    const last = turns[turns.length - 1]
    const found = last && last.role === 'user' ? await fetchProjectContext(last.content) : null
    const sent = found
      ? [...turns.slice(0, -1), { role: 'user' as const, content: withProjectContext(last.content, found.context) }]
      : turns
    const result = await send(sent)
    if (result && result.text.trim()) {
      const footer = result.stopped ? '' : referencesFooter(found?.references ?? [])
      addMessage(conversationId, {
        role: 'assistant',
        content: result.stopped ? `${result.text}\n\n[stopped]` : `${result.text}${footer}`,
        timing: {
          prompt_ms: 0,
          generation_ms: result.generationMs,
          tokens_per_second: result.tokensPerSecond,
        },
      })
      if (!result.stopped) await afterReply(conversationId, result.text)
    }
  }

  /** Optional follow-up actions on the first code block of a finished reply. */
  const afterReply = async (conversationId: string, text: string) => {
    if (!autoOpenEditor && !autoRunCode) return
    const block = parseMessageParts(text).find(
      (part) => part.type === 'code' && part.closed && part.code.trim(),
    )
    if (!block || block.type !== 'code') return

    if (autoOpenEditor) {
      try {
        await invoke('open_in_editor', { language: block.language, code: block.code })
      } catch (err) {
        addMessage(conversationId, { role: 'assistant', content: `Could not open VS Code: ${String(err)}` })
      }
    }

    const language = runnableLanguage(block.language)
    if (!autoRunCode || !language) return
    try {
      if (needsKeyboard(language, block.code)) {
        // Programs that ask for typed input need a real terminal window.
        await invoke('run_in_terminal', { language, code: block.code })
        addMessage(conversationId, {
          role: 'assistant',
          content: 'This program asks for keyboard input, so it was opened in a separate terminal window.',
        })
      } else {
        const output = await invoke<RunOutput>('run_code', { language, code: block.code })
        addMessage(conversationId, { role: 'assistant', content: formatRunOutput(language, output) })
      }
    } catch (err) {
      addMessage(conversationId, { role: 'assistant', content: `Could not run the code: ${String(err)}` })
    }
  }

  const handleSubmit = async (e: React.SyntheticEvent) => {
    e.preventDefault()
    if (!input.trim() || isGenerating || !modelReady) return

    const prompt = buildPrompt(expandSlash(input) ?? input, attachments)
    // The whole conversation goes to the backend, which applies the model's chat template
    // and trims the oldest messages to fit the context window.
    const history = messages.map((m) => ({ role: m.role, content: m.content }))
    const conversationId = addMessage(useChatStore.getState().activeId, {
      role: 'user',
      content: prompt,
    })
    setInput('')
    setPreviewDismissed(false)
    setAttachments([])
    setAttachError(null)

    await runReply(conversationId, [...history, { role: 'user', content: prompt }])
  }

  const handleRegenerate = async () => {
    if (isGenerating || !modelReady) return
    const { conversations, activeId } = useChatStore.getState()
    const conversation = conversations.find((c) => c.id === activeId)
    if (!conversation) return
    const last = conversation.messages[conversation.messages.length - 1]
    if (last?.role !== 'assistant') return
    const turns = conversation.messages.slice(0, -1).map((m) => ({ role: m.role, content: m.content }))
    dropLastAssistant(conversation.id)
    await runReply(conversation.id, turns)
  }

  const handleStop = () => {
    stop()
  }

  const handleAttach = async () => {
    setAttachError(null)
    if (attachments.length >= MAX_ATTACHMENTS) {
      setAttachError(`You can attach up to ${MAX_ATTACHMENTS} files per message.`)
      return
    }
    try {
      const path = await openFileDialog({ multiple: false, directory: false })
      if (typeof path !== 'string') return
      const file = await invoke<AttachedFile>('read_text_file', { path })
      setAttachments((current) => [...current, file])
    } catch (err) {
      setAttachError(String(err))
    }
  }

  return (
    <div className="flex flex-1 min-h-0 overflow-hidden">
    <div className="flex flex-col flex-1 min-w-0 min-h-0 overflow-hidden">
      {/* Messages Area */}
      <div className="flex-1 overflow-y-auto p-4 space-y-6 scrollbar-thin">
        {messages.length === 0 && !isGenerating && (
          <div className="flex flex-col items-center justify-center h-full text-center text-slate-500 dark:text-slate-400">
            <Bot className="w-16 h-16 mb-4 text-brand-500/50" />
            <h3 className="text-lg font-medium mb-2">Welcome to AiMitra</h3>
            <p className="text-sm max-w-xs">
              Your local AI code assistant. Ask me to write, explain, or debug code — all running privately on your machine.
            </p>
            <p className="mt-4 text-xs text-slate-400">Try one of these:</p>
            <div className="mt-2 flex flex-wrap gap-2 justify-center max-w-xl">
              {pickStarters(dayNumber()).map((suggestion) => (
                <button
                  key={suggestion}
                  onClick={() => { setInput(suggestion); textareaRef.current?.focus(); }}
                  className="btn-secondary text-sm px-3 py-1.5"
                >
                  {suggestion}
                </button>
              ))}
            </div>
            <p className="mt-6 max-w-sm text-xs text-slate-400">💡 {pickTip(dayNumber())}</p>
          </div>
        )}

        {messages.map((message, index) => (
          <div key={message.id} className={cn('flex gap-3', message.role === 'user' && 'flex-row-reverse')}>
            <div
              className={cn(
                'w-8 h-8 rounded-full flex items-center justify-center flex-shrink-0',
                message.role === 'user'
                  ? 'bg-brand-100 dark:bg-brand-900/30 text-brand-600 dark:text-brand-400'
                  : 'bg-slate-100 dark:bg-slate-800 text-slate-600 dark:text-slate-400'
              )}
            >
              {message.role === 'user' ? <User className="w-4 h-4" /> : <Bot className="w-4 h-4" />}
            </div>
            <div className={cn('flex-1 min-w-0', message.role === 'user' && 'text-right')}>
              <div className={cn(
                'relative rounded-2xl p-4 max-w-[85%]',
                message.role === 'user'
                  ? 'bg-brand-50 dark:bg-brand-900/20 ml-auto text-slate-900 dark:text-slate-100 rounded-tr-sm'
                  : 'bg-slate-100 dark:bg-slate-800 mr-auto text-slate-900 dark:text-slate-100 rounded-tl-sm'
              )}>
                <MessageContent content={message.content} />
                {message.role === 'assistant' && <MessageProject content={message.content} title={chatTitle} />}
                <div className="flex items-center justify-end gap-2 mt-2">
                  <span className="text-xs text-slate-500 dark:text-slate-400">
                    {new Date(message.timestamp).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' })}
                  </span>
                  {message.role === 'assistant' && (
                    <>
                      <CopyButton
                        text={message.content}
                        label="Copy reply"
                        className="btn-ghost hover:bg-slate-200 dark:hover:bg-slate-700"
                      />
                      {index === messages.length - 1 && !isGenerating && modelReady && (
                        <button
                          onClick={handleRegenerate}
                          className="btn-ghost p-1.5 hover:bg-slate-200 dark:hover:bg-slate-700"
                          title="Regenerate response"
                          aria-label="Regenerate response"
                        >
                          <RefreshCw className="w-4 h-4" />
                        </button>
                      )}
                      {message.timing && (
                        <span className="text-xs text-slate-500 dark:text-slate-400 flex items-center gap-1">
                          <Zap className="w-3 h-3" />
                          {message.timing.tokens_per_second?.toFixed(1)} tok/s
                        </span>
                      )}
                    </>
                  )}
                </div>
              </div>
            </div>
          </div>
        ))}

        {/* Streaming response */}
        {isGenerating && (
          <div className="flex gap-3 animate-in">
            <div className="w-8 h-8 rounded-full bg-slate-100 dark:bg-slate-800 flex items-center justify-center flex-shrink-0">
              <Bot className="w-4 h-4 text-slate-600 dark:text-slate-400" />
            </div>
            <div className="flex-1">
              <div className="bg-slate-100 dark:bg-slate-800 rounded-2xl p-4 max-w-[85%] rounded-tl-sm">
                <pre className="whitespace-pre-wrap text-sm font-mono leading-relaxed">{currentResponse || 'Thinking…'}<span className="animate-pulse text-brand-500">█</span></pre>
              </div>
            </div>
          </div>
        )}

        <div ref={messagesEndRef} />
      </div>

      {/* Error Banner */}
      {error && (() => {
        const friendly = friendlyError(error)
        return (
          <div className="border-t border-amber-200 dark:border-amber-800 p-3 bg-amber-50 dark:bg-amber-900/20" role="alert">
            <p className="text-sm font-medium text-amber-900 dark:text-amber-100">{friendly.title}</p>
            <p className="mt-0.5 text-sm text-amber-800 dark:text-amber-200">{friendly.hint}</p>
            {friendly.raw && friendly.title !== friendly.raw && (
              <>
                <button
                  type="button"
                  onClick={() => setShowErrorDetails((v) => !v)}
                  className="mt-1 text-xs text-amber-700 underline dark:text-amber-300"
                >
                  {showErrorDetails ? 'Hide details' : 'Show details'}
                </button>
                {showErrorDetails && (
                  <pre className="mt-1 max-h-32 overflow-auto whitespace-pre-wrap rounded bg-white/60 p-2 text-xs text-slate-700 dark:bg-black/30 dark:text-slate-300">
                    {friendly.raw}
                  </pre>
                )}
              </>
            )}
          </div>
        )
      })()}

      {/* Input Area */}
      <form onSubmit={handleSubmit} className="border-t border-slate-200 dark:border-slate-700 p-4">
        {models.length === 0 && !loadingModel && (
          <div className="mb-3 flex items-center gap-2 rounded-lg bg-amber-50 px-3 py-2 text-sm text-amber-800 dark:bg-amber-900/20 dark:text-amber-200">
            <AlertTriangle className="h-4 w-4 flex-shrink-0" aria-hidden="true" />
            <span>No model yet.</span>
            <button type="button" onClick={onOpenModels} className="font-medium underline">
              Download a small model
            </button>
            <span>to start chatting. It activates automatically.</span>
          </div>
        )}

        {attachments.length > 0 && (
          <div className="mb-2 flex flex-wrap gap-2">
            {attachments.map((file, i) => (
              <span
                key={`${file.name}-${i}`}
                className="inline-flex items-center gap-1 rounded-full bg-slate-100 px-2.5 py-1 text-xs text-slate-700 dark:bg-slate-800 dark:text-slate-300"
                title={file.truncated ? 'Only the first part of this file is sent' : undefined}
              >
                <Paperclip className="h-3 w-3" aria-hidden="true" />
                {file.name}
                {file.truncated && ' (shortened)'}
                <button
                  type="button"
                  onClick={() => setAttachments((cur) => cur.filter((_, idx) => idx !== i))}
                  aria-label={`Remove ${file.name}`}
                  className="ml-1 text-slate-400 hover:text-red-600"
                >
                  <X className="h-3 w-3" />
                </button>
              </span>
            ))}
          </div>
        )}
        {attachError && <p className="mb-2 text-xs text-red-600 dark:text-red-400">{attachError}</p>}

        <div className="flex gap-2">
          <textarea
            ref={textareaRef}
            value={input}
            onChange={(e) => setInput(e.target.value)}
            placeholder={
              loadingModel
                ? 'Loading the model…'
                : currentModel
                  ? 'Ask me to write, explain, or debug code...'
                  : 'Pick or download a model to start...'
            }
            className="flex-1 input resize-none min-h-[56px] max-h-48 font-mono text-sm"
            rows={1}
            disabled={isGenerating}
            onKeyDown={(e) => {
              if (e.key === 'Enter' && !e.shiftKey && !e.nativeEvent.isComposing) {
                e.preventDefault()
                handleSubmit(e)
              }
            }}
          />
          <div className="flex flex-col gap-2 justify-end">
            {isGenerating ? (
              <button type="button" onClick={handleStop} className="btn-danger">
                <X className="w-4 h-4" />
                <span className="hidden sm:inline">Stop</span>
              </button>
            ) : (
              <button type="submit" disabled={!input.trim() || !modelReady} className="btn-primary">
                <Send className="w-4 h-4" />
                <span className="hidden sm:inline">Send</span>
              </button>
            )}
          </div>
        </div>

        {suggestSlash(input).length > 0 && (
          <div className="mt-1 rounded-lg border border-slate-200 bg-white p-1 text-sm dark:border-slate-700 dark:bg-slate-900">
            {suggestSlash(input).map((c) => (
              <button
                key={c.name}
                type="button"
                onClick={() => {
                  setInput(`/${c.name} `)
                  textareaRef.current?.focus()
                }}
                className="flex w-full items-baseline gap-2 rounded px-2 py-1 text-left hover:bg-slate-100 dark:hover:bg-slate-800"
              >
                <span className="font-mono text-brand-600">/{c.name}</span>
                <span className="text-xs text-slate-500">{c.hint}</span>
              </button>
            ))}
          </div>
        )}

        {(() => {
          const usage = contextUsage([...messages.map((m) => m.content), input], contextLimit)
          if (usage.fraction < 0.5) return null
          return (
            <p
              className={`mt-1 text-xs ${usage.level === 'ok' ? 'text-slate-500' : 'text-amber-600'}`}
              title="Rough estimate (about 4 characters per token). Raise the context length in Settings if your computer has enough RAM."
            >
              Chat size ≈ {usage.used} / {usage.limit} tokens
              {usage.level !== 'ok' && ' — the oldest messages will be left out. Start a new chat for a fresh start.'}
            </p>
          )
        })()}

        <div className="mt-2 flex flex-wrap items-center gap-2">
          <ProjectChip />
          <div className="flex items-center gap-3 text-xs text-slate-600 dark:text-slate-400">
            <span>After each reply:</span>
            <label className="flex items-center gap-1">
              <input
                type="checkbox"
                checked={autoOpenEditor}
                onChange={(e) => setAutoOpenEditor(e.target.checked)}
              />
              Open in VS Code
            </label>
            <label className="flex items-center gap-1">
              <input
                type="checkbox"
                checked={autoRunCode}
                onChange={(e) => {
                  if (
                    e.target.checked &&
                    !window.confirm(
                      'AiMitra will run the Python or JavaScript code from each reply on your computer, with your own permissions, and show the output here. AI-written code can be wrong or harmful. Turn this on only if you accept that. Continue?',
                    )
                  ) {
                    return
                  }
                  setAutoRunCode(e.target.checked)
                }}
              />
              Run code
            </label>
          </div>
          <button
            type="button"
            onClick={handleAttach}
            disabled={isGenerating}
            className="btn-ghost px-2 py-1 text-xs"
            title="Attach a text or code file"
          >
            <Paperclip className="h-3.5 w-3.5" aria-hidden="true" />
            <span>Attach file</span>
          </button>

          <div className="ml-auto flex items-center gap-2 text-xs text-slate-500 dark:text-slate-400">
            {loadingModel && <Loader2 className="h-3.5 w-3.5 animate-spin" aria-hidden="true" />}
            <label htmlFor="chat-model" className="sr-only">
              Model
            </label>
            <select
              id="chat-model"
              value={currentModel}
              disabled={isGenerating || Boolean(loadingModel)}
              onChange={(e) => {
                if (e.target.value === '__more') onOpenModels()
                else if (e.target.value) onModelChange(e.target.value)
              }}
              className="max-w-[16rem] rounded-lg border border-slate-200 bg-white px-2 py-1 text-xs text-slate-800 dark:border-slate-700 dark:bg-slate-800 dark:text-slate-100"
            >
              {!currentModel && <option value="">No model active</option>}
              {models.map((m) => {
                const fit = ramFit(totalRamGB, m.ramRequiredGB)
                const hint = fit === 'too-big' ? ' – may not fit in RAM' : fit === 'tight' ? ' – tight on RAM' : ''
                return (
                  <option key={m.id} value={m.id}>
                    {m.name}
                    {hint}
                  </option>
                )
              })}
              <option value="__more">Get more models…</option>
            </select>
          </div>
        </div>

        <p className="text-xs text-slate-500 dark:text-slate-400 mt-2 text-center">
          Press <kbd className="px-1.5 py-0.5 bg-slate-100 dark:bg-slate-800 rounded text-slate-700 dark:text-slate-300">Enter</kbd> to send, <kbd className="px-1.5 py-0.5 bg-slate-100 dark:bg-slate-800 rounded text-slate-700 dark:text-slate-300">Shift+Enter</kbd> for new line
        </p>
      </form>
    </div>
    {previewHtml && !previewDismissed && (
      <LivePreview html={previewHtml} generating={isGenerating} onClose={() => setPreviewDismissed(true)} />
    )}
    </div>
  )
}
