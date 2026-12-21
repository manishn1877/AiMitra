// Chats written by AiMitra <= 0.3 live in localStorage ("aimitra-chats", zustand persist format).
// They are imported once into the database; the old key is kept as a backup.

export const LEGACY_KEY = 'aimitra-chats'
export const BACKUP_KEY = 'aimitra-chats.migrated-backup'

export interface LegacyConversation {
  id: string
  title: string
  createdAt: number
  updatedAt: number
  messages: { id?: string; role: 'user' | 'assistant'; content: string; timestamp?: number; timing?: unknown }[]
}

/** Extracts valid conversations from the raw localStorage string; never throws. */
export function parseLegacy(raw: string | null): LegacyConversation[] {
  if (!raw) return []
  try {
    const data = JSON.parse(raw) as { state?: { conversations?: unknown } }
    const list = data?.state?.conversations
    if (!Array.isArray(list)) return []
    const out: LegacyConversation[] = []
    for (const c of list) {
      if (!c || typeof c !== 'object') continue
      const o = c as Record<string, unknown>
      if (typeof o.id !== 'string' || !Array.isArray(o.messages)) continue
      const messages = (o.messages as unknown[]).filter(
        (m): m is LegacyConversation['messages'][number] =>
          !!m && typeof m === 'object' && ['user', 'assistant'].includes((m as { role?: string }).role ?? '') && typeof (m as { content?: unknown }).content === 'string',
      )
      if (messages.length === 0) continue
      out.push({
        id: o.id,
        title: typeof o.title === 'string' ? o.title : 'Imported chat',
        createdAt: typeof o.createdAt === 'number' ? o.createdAt : Date.now(),
        updatedAt: typeof o.updatedAt === 'number' ? o.updatedAt : Date.now(),
        messages,
      })
    }
    return out
  } catch {
    return []
  }
}

/** Moves the old chats into the database. Returns how many were imported. */
export async function migrateLegacyChats(
  importFn: (conversations: LegacyConversation[]) => Promise<number>,
  storage: Pick<Storage, 'getItem' | 'setItem' | 'removeItem'> = localStorage,
): Promise<number> {
  const raw = storage.getItem(LEGACY_KEY)
  const chats = parseLegacy(raw)
  if (!raw || chats.length === 0) return 0
  const n = await importFn(chats)
  // Keep a backup copy rather than deleting the user's only copy of their history.
  storage.setItem(BACKUP_KEY, raw)
  storage.removeItem(LEGACY_KEY)
  return n
}
