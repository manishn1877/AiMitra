import { create } from 'zustand'
import { api, type Conversation, type Folder, type PathItem, type Persona, type SearchResult } from './api'
import { migrateLegacyChats } from './legacyMigration'

interface ConvState {
  ready: boolean
  conversations: Conversation[]
  folders: Folder[]
  personas: Persona[]
  /** null = a new chat that is not saved until the first message. */
  activeId: string | null
  /** The visible branch of the active conversation, root first. */
  path: PathItem[]
  showArchived: boolean
  init: () => Promise<void>
  refresh: () => Promise<void>
  refreshPath: () => Promise<void>
  select: (id: string | null) => Promise<void>
  /** Called after a send: make `id` active and reload everything that changed. */
  adopt: (id: string) => Promise<void>
  remove: (id: string) => Promise<void>
  removeAll: () => Promise<void>
  rename: (id: string, title: string) => Promise<void>
  setFlags: (id: string, flags: { pinned?: boolean; archived?: boolean }) => Promise<void>
  move: (id: string, folderId: string | null) => Promise<void>
  switchBranch: (messageId: string) => Promise<void>
  fork: (messageId: string) => Promise<void>
  setShowArchived: (v: boolean) => Promise<void>
  search: (q: string) => Promise<SearchResult[]>
}

export const useConvStore = create<ConvState>()((set, get) => ({
  ready: false,
  conversations: [],
  folders: [],
  personas: [],
  activeId: null,
  path: [],
  showArchived: false,

  init: async () => {
    try {
      await migrateLegacyChats((c) => api.convImportLegacy(c))
    } catch (err) {
      console.error('Could not import old chats:', err)
    }
    await get().refresh()
    set({ ready: true })
  },

  refresh: async () => {
    const [conversations, folders, personas] = await Promise.all([
      api.convList({ archived: get().showArchived }),
      api.folderList(),
      api.personaList(),
    ])
    set({ conversations, folders, personas })
  },

  refreshPath: async () => {
    const id = get().activeId
    set({ path: id ? await api.convPath(id) : [] })
  },

  select: async (id) => {
    set({ activeId: id, path: [] })
    if (id) await get().refreshPath()
  },

  adopt: async (id) => {
    set({ activeId: id })
    await Promise.all([get().refresh(), get().refreshPath()])
  },

  remove: async (id) => {
    await api.convDelete(id)
    if (get().activeId === id) set({ activeId: null, path: [] })
    await get().refresh()
  },

  removeAll: async () => {
    await api.convDeleteAll()
    set({ activeId: null, path: [] })
    await get().refresh()
  },

  rename: async (id, title) => {
    const clean = title.replace(/\s+/g, ' ').trim().slice(0, 80)
    if (!clean) return
    await api.convRename(id, clean)
    await get().refresh()
  },

  setFlags: async (id, flags) => {
    await api.convSetFlags(id, flags.pinned, flags.archived)
    await get().refresh()
  },

  move: async (id, folderId) => {
    await api.convMove(id, folderId)
    await get().refresh()
  },

  switchBranch: async (messageId) => {
    await api.convSwitchBranch(messageId)
    await get().refreshPath()
  },

  fork: async (messageId) => {
    const id = get().activeId
    if (!id) return
    const copy = await api.convFork(id, messageId)
    await get().adopt(copy.id)
  },

  setShowArchived: async (v) => {
    set({ showArchived: v })
    await get().refresh()
  },

  search: (q) => api.convSearch(q, 30),
}))

/** Groups the flat list for the sidebar: pinned first, then by folder, then the rest. */
export function groupForSidebar(conversations: Conversation[], folders: Folder[]) {
  const pinned = conversations.filter((c) => c.pinned)
  const byFolder = folders.map((f) => ({ folder: f, items: conversations.filter((c) => !c.pinned && c.folderId === f.id) }))
  const known = new Set(folders.map((f) => f.id))
  const loose = conversations.filter((c) => !c.pinned && (!c.folderId || !known.has(c.folderId)))
  return { pinned, byFolder, loose }
}
