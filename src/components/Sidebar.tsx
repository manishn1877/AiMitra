import { useEffect, useRef, useState } from 'react'
import { Archive, ArchiveRestore, ChevronDown, ChevronRight, Folder as FolderIcon, FolderPlus, MoreHorizontal, Pencil, Pin, PinOff, Plus, Search, Trash2, X } from 'lucide-react'
import { cn } from '../lib/utils'
import { api, type Conversation, type SearchResult } from '../lib/api'
import { groupForSidebar, useConvStore } from '../lib/convStore'

export function Sidebar({ onOpen }: { onOpen: () => void }) {
  const { conversations, folders, activeId, select, refresh, remove, rename, setFlags, move, showArchived, setShowArchived } = useConvStore()
  const [query, setQuery] = useState('')
  const [results, setResults] = useState<SearchResult[] | null>(null)
  const [editing, setEditing] = useState<string | null>(null)
  const [draft, setDraft] = useState('')
  const [menu, setMenu] = useState<string | null>(null)
  const [collapsed, setCollapsed] = useState<Record<string, boolean>>({})
  const [newFolder, setNewFolder] = useState(false)
  const [folderName, setFolderName] = useState('')
  const timer = useRef<number | undefined>(undefined)

  useEffect(() => {
    window.clearTimeout(timer.current)
    if (!query.trim()) return setResults(null)
    timer.current = window.setTimeout(() => {
      useConvStore.getState().search(query.trim()).then(setResults).catch(() => setResults([]))
    }, 180)
    return () => window.clearTimeout(timer.current)
  }, [query, conversations])

  useEffect(() => {
    if (!menu) return
    const close = () => setMenu(null)
    window.addEventListener('click', close)
    return () => window.removeEventListener('click', close)
  }, [menu])

  const open = (id: string) => {
    void select(id)
    onOpen()
  }
  const { pinned, byFolder, loose } = groupForSidebar(conversations, folders)

  const Row = ({ c, snippet }: { c: Conversation; snippet?: string }) => (
    <div className={cn('group relative flex items-center rounded-lg text-sm transition', c.id === activeId ? 'bg-brand-50 text-brand-700 dark:bg-brand-900/30 dark:text-brand-200' : 'hover:bg-slate-100 dark:hover:bg-slate-800')}>
      {editing === c.id ? (
        <input autoFocus className="m-1 w-full rounded border border-brand-500 bg-transparent px-2 py-1 text-sm outline-none" value={draft} onChange={(e) => setDraft(e.target.value)} onBlur={() => { void rename(c.id, draft); setEditing(null) }} onKeyDown={(e) => { if (e.key === 'Enter') e.currentTarget.blur(); if (e.key === 'Escape') setEditing(null) }} aria-label="Chat title" />
      ) : (
        <button type="button" onClick={() => open(c.id)} className="min-w-0 flex-1 px-2.5 py-1.5 text-left" title={c.title}>
          <span className="flex items-center gap-1.5">{c.pinned && <Pin className="h-3 w-3 flex-shrink-0 text-brand-500" />}<span className="truncate">{c.title}</span></span>
          {snippet && <span className="mt-0.5 block truncate text-xs text-slate-500">{snippet.replace(/<\/?mark>/g, '')}</span>}
        </button>
      )}
      <button type="button" aria-label="Chat options" onClick={(e) => { e.stopPropagation(); setMenu(menu === c.id ? null : c.id) }} className="mr-1 rounded p-1 opacity-0 hover:bg-slate-200 focus:opacity-100 group-hover:opacity-100 dark:hover:bg-slate-700"><MoreHorizontal className="h-4 w-4" /></button>
      {menu === c.id && (
        <div className="absolute right-1 top-full z-30 mt-1 w-48 rounded-xl border border-slate-200 bg-white p-1 text-sm shadow-xl dark:border-slate-700 dark:bg-slate-900" onClick={(e) => e.stopPropagation()}>
          <MenuBtn icon={<Pencil className="h-3.5 w-3.5" />} label="Rename" onClick={() => { setDraft(c.title); setEditing(c.id); setMenu(null) }} />
          <MenuBtn icon={c.pinned ? <PinOff className="h-3.5 w-3.5" /> : <Pin className="h-3.5 w-3.5" />} label={c.pinned ? 'Unpin' : 'Pin'} onClick={() => { void setFlags(c.id, { pinned: !c.pinned }); setMenu(null) }} />
          <MenuBtn icon={c.archived ? <ArchiveRestore className="h-3.5 w-3.5" /> : <Archive className="h-3.5 w-3.5" />} label={c.archived ? 'Restore' : 'Archive'} onClick={() => { void setFlags(c.id, { archived: !c.archived }); setMenu(null) }} />
          {folders.length > 0 && (
            <div className="border-t border-slate-200 py-1 dark:border-slate-700">
              <p className="px-2 pb-1 text-[11px] uppercase text-slate-400">Move to</p>
              {c.folderId && <MenuBtn icon={<X className="h-3.5 w-3.5" />} label="No folder" onClick={() => { void move(c.id, null); setMenu(null) }} />}
              {folders.filter((f) => f.id !== c.folderId).map((f) => <MenuBtn key={f.id} icon={<FolderIcon className="h-3.5 w-3.5" />} label={f.name} onClick={() => { void move(c.id, f.id); setMenu(null) }} />)}
            </div>
          )}
          <MenuBtn danger icon={<Trash2 className="h-3.5 w-3.5" />} label="Delete" onClick={() => { setMenu(null); if (confirm(`Delete “${c.title}”?`)) void remove(c.id) }} />
        </div>
      )}
    </div>
  )

  const createFolder = async () => {
    const n = folderName.trim()
    setNewFolder(false)
    setFolderName('')
    if (n) {
      await api.folderCreate(n)
      await refresh()
    }
  }

  return (
    <div className="mt-3 border-t border-slate-200 pt-3 dark:border-slate-700">
      <div className="mb-2 flex items-center gap-1 px-1">
        <button type="button" onClick={() => { void select(null); onOpen() }} className="btn-primary flex flex-1 items-center justify-center gap-1.5 px-3 py-1.5 text-sm"><Plus className="h-4 w-4" /> New chat</button>
        <button type="button" onClick={() => setNewFolder(true)} className="btn-ghost p-2" aria-label="New folder" title="New folder"><FolderPlus className="h-4 w-4" /></button>
      </div>
      <div className="relative mb-2 px-1">
        <Search className="pointer-events-none absolute left-3 top-1/2 h-3.5 w-3.5 -translate-y-1/2 text-slate-400" />
        <input value={query} onChange={(e) => setQuery(e.target.value)} placeholder="Search chats…  (pinned:true)" className="w-full rounded-lg border border-slate-200 bg-transparent py-1.5 pl-8 pr-2 text-xs outline-none focus:border-brand-500 dark:border-slate-700" aria-label="Search chats" />
      </div>
      {newFolder && <input autoFocus value={folderName} onChange={(e) => setFolderName(e.target.value)} onBlur={() => void createFolder()} onKeyDown={(e) => { if (e.key === 'Enter') e.currentTarget.blur(); if (e.key === 'Escape') { setFolderName(''); setNewFolder(false) } }} placeholder="Folder name" className="mx-1 mb-2 w-[calc(100%-0.5rem)] rounded border border-brand-500 bg-transparent px-2 py-1 text-sm outline-none" aria-label="Folder name" />}

      {results ? (
        <div className="space-y-0.5">
          {results.length === 0 && <p className="px-2 text-xs text-slate-500">No chats match.</p>}
          {results.map((r) => <Row key={r.conversation.id} c={r.conversation} snippet={r.snippet} />)}
        </div>
      ) : (
        <div className="space-y-2">
          {pinned.length > 0 && <Group title="Pinned">{pinned.map((c) => <Row key={c.id} c={c} />)}</Group>}
          {byFolder.map(({ folder, items }) => (
            <div key={folder.id}>
              <div className="group flex items-center">
                <button type="button" onClick={() => setCollapsed((s) => ({ ...s, [folder.id]: !s[folder.id] }))} className="flex flex-1 items-center gap-1 px-2 py-1 text-xs font-semibold uppercase tracking-wide text-slate-500" aria-expanded={!collapsed[folder.id]}>
                  {collapsed[folder.id] ? <ChevronRight className="h-3.5 w-3.5" /> : <ChevronDown className="h-3.5 w-3.5" />}<FolderIcon className="h-3.5 w-3.5" /><span className="truncate">{folder.name}</span><span className="ml-1 font-normal">{items.length}</span>
                </button>
                <button type="button" className="mr-1 rounded p-1 opacity-0 hover:bg-slate-200 group-hover:opacity-100 dark:hover:bg-slate-700" aria-label={`Delete folder ${folder.name}`} title="Delete folder (chats are kept)" onClick={() => confirm(`Delete the folder “${folder.name}”? Its chats are kept.`) && void api.folderDelete(folder.id).then(refresh)}><Trash2 className="h-3.5 w-3.5" /></button>
              </div>
              {!collapsed[folder.id] && <div className="space-y-0.5 pl-2">{items.map((c) => <Row key={c.id} c={c} />)}</div>}
            </div>
          ))}
          <Group title={pinned.length || byFolder.length ? 'Chats' : 'Recent'}>
            {loose.length === 0 && <p className="px-2 text-xs text-slate-500">{showArchived ? 'No archived chats.' : 'No chats yet.'}</p>}
            {loose.map((c) => <Row key={c.id} c={c} />)}
          </Group>
          <button type="button" onClick={() => void setShowArchived(!showArchived)} className="w-full px-2 py-1 text-left text-xs text-slate-500 hover:text-slate-800 dark:hover:text-slate-200">{showArchived ? '← Back to chats' : 'Show archived'}</button>
        </div>
      )}
    </div>
  )
}

function Group({ title, children }: { title: string; children: React.ReactNode }) {
  return <div><p className="px-2 pb-1 text-xs font-semibold uppercase tracking-wide text-slate-500">{title}</p><div className="space-y-0.5">{children}</div></div>
}

function MenuBtn({ icon, label, onClick, danger }: { icon: React.ReactNode; label: string; onClick: () => void; danger?: boolean }) {
  return <button type="button" onClick={onClick} className={cn('flex w-full items-center gap-2 rounded-lg px-2 py-1.5 text-left hover:bg-slate-100 dark:hover:bg-slate-800', danger && 'text-red-600')}>{icon}{label}</button>
}
