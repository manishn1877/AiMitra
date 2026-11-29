import { useState } from 'react'
import { Download, MessageSquare, Pencil, Plus, Search, Trash2 } from 'lucide-react'
import { cn } from '../lib/utils'
import { useChatStore, type Conversation } from '../lib/chatStore'
import { conversationToMarkdown, filterConversations, safeFileName } from '../lib/chatTools'

function exportChat(conversation: Conversation) {
  const blob = new Blob([conversationToMarkdown(conversation)], { type: 'text/markdown' })
  const url = URL.createObjectURL(blob)
  const link = document.createElement('a')
  link.href = url
  link.download = safeFileName(conversation.title)
  document.body.appendChild(link)
  link.click()
  link.remove()
  setTimeout(() => URL.revokeObjectURL(url), 1000)
}

export function ChatHistory({ onOpen }: { onOpen: () => void }) {
  const conversations = useChatStore((s) => s.conversations)
  const activeId = useChatStore((s) => s.activeId)
  const startNewChat = useChatStore((s) => s.startNewChat)
  const selectChat = useChatStore((s) => s.selectChat)
  const deleteChat = useChatStore((s) => s.deleteChat)
  const renameChat = useChatStore((s) => s.renameChat)
  const [query, setQuery] = useState('')
  const [editingId, setEditingId] = useState<string | null>(null)
  const [draftTitle, setDraftTitle] = useState('')

  const visible = filterConversations(conversations, query)

  const finishRename = () => {
    if (editingId) renameChat(editingId, draftTitle)
    setEditingId(null)
  }

  return (
    <div className="mt-4 border-t border-slate-200 pt-3 dark:border-slate-700">
      <div className="mb-2 flex items-center justify-between px-3">
        <span className="text-xs font-semibold uppercase tracking-wide text-slate-500 dark:text-slate-400">
          Chat history
        </span>
        <button
          type="button"
          onClick={() => {
            startNewChat()
            onOpen()
          }}
          className="btn-ghost p-1.5"
          aria-label="New chat"
          title="New chat"
        >
          <Plus className="h-4 w-4" />
        </button>
      </div>

      {conversations.length > 3 && (
        <div className="relative mb-2 px-2">
          <Search className="pointer-events-none absolute left-4 top-1/2 h-3.5 w-3.5 -translate-y-1/2 text-slate-400" />
          <input
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder="Search chats"
            aria-label="Search chats"
            className="w-full rounded-lg border border-slate-200 bg-white py-1.5 pl-8 pr-2 text-sm text-slate-900 placeholder:text-slate-400 dark:border-slate-700 dark:bg-slate-800 dark:text-slate-100"
          />
        </div>
      )}

      {conversations.length === 0 ? (
        <p className="px-3 text-xs text-slate-500 dark:text-slate-400">
          Your conversations will appear here.
        </p>
      ) : visible.length === 0 ? (
        <p className="px-3 text-xs text-slate-500 dark:text-slate-400">No chats match.</p>
      ) : (
        <ul className="space-y-1">
          {visible.map((c) => (
            <li key={c.id} className="group relative">
              {editingId === c.id ? (
                <input
                  autoFocus
                  value={draftTitle}
                  onChange={(e) => setDraftTitle(e.target.value)}
                  onBlur={finishRename}
                  onKeyDown={(e) => {
                    if (e.key === 'Enter') finishRename()
                    if (e.key === 'Escape') setEditingId(null)
                  }}
                  aria-label="Chat name"
                  className="w-full rounded-lg border border-brand-400 bg-white px-3 py-2 text-sm text-slate-900 dark:bg-slate-800 dark:text-slate-100"
                />
              ) : (
                <>
                  <button
                    type="button"
                    onClick={() => {
                      selectChat(c.id)
                      onOpen()
                    }}
                    onDoubleClick={() => {
                      setEditingId(c.id)
                      setDraftTitle(c.title)
                    }}
                    className={cn(
                      'flex w-full items-center gap-2 rounded-lg px-3 py-2 pr-24 text-left text-sm transition-colors',
                      c.id === activeId
                        ? 'bg-brand-50 text-brand-700 dark:bg-brand-900/30 dark:text-brand-300'
                        : 'text-slate-600 hover:bg-slate-100 dark:text-slate-400 dark:hover:bg-slate-800',
                    )}
                    title={c.title}
                  >
                    <MessageSquare className="h-4 w-4 flex-shrink-0" aria-hidden="true" />
                    <span className="truncate">{c.title}</span>
                  </button>
                  <div className="absolute right-1 top-1/2 flex -translate-y-1/2 opacity-0 focus-within:opacity-100 group-hover:opacity-100">
                    <button
                      type="button"
                      onClick={() => {
                        setEditingId(c.id)
                        setDraftTitle(c.title)
                      }}
                      className="rounded p-1.5 text-slate-400 hover:bg-slate-200 hover:text-slate-700 dark:hover:bg-slate-700 dark:hover:text-slate-200"
                      aria-label={`Rename chat ${c.title}`}
                      title="Rename"
                    >
                      <Pencil className="h-4 w-4" />
                    </button>
                    <button
                      type="button"
                      onClick={() => exportChat(c)}
                      className="rounded p-1.5 text-slate-400 hover:bg-slate-200 hover:text-slate-700 dark:hover:bg-slate-700 dark:hover:text-slate-200"
                      aria-label={`Export chat ${c.title} as Markdown`}
                      title="Export as Markdown"
                    >
                      <Download className="h-4 w-4" />
                    </button>
                    <button
                      type="button"
                      onClick={() => {
                        if (window.confirm(`Delete "${c.title}"?`)) deleteChat(c.id)
                      }}
                      className="rounded p-1.5 text-slate-400 hover:bg-slate-200 hover:text-red-600 dark:hover:bg-slate-700"
                      aria-label={`Delete chat ${c.title}`}
                      title="Delete"
                    >
                      <Trash2 className="h-4 w-4" />
                    </button>
                  </div>
                </>
              )}
            </li>
          ))}
        </ul>
      )}
    </div>
  )
}
