// Keyboard shortcuts for the main window. Kept as plain data + one matcher so they are testable
// and the help dialog always lists exactly what works.

import { VIEW_LIST, type View } from './views'

export type ShortcutAction =
  | { type: 'view'; view: View }
  | { type: 'palette' }
  | { type: 'new-chat' }
  | { type: 'toggle-sidebar' }
  | { type: 'focus-composer' }
  | { type: 'show-help' }

export interface KeyLike {
  key: string
  ctrlKey: boolean
  metaKey: boolean
  shiftKey: boolean
  altKey: boolean
}

/** Ctrl+1 … Ctrl+9 open the first nine pages in sidebar order. */
const VIEW_KEYS: Record<string, View> = Object.fromEntries(VIEW_LIST.slice(0, 9).map((v, i) => [String(i + 1), v.id]))

/** Ctrl (or Cmd on macOS) plus a key. Shift/Alt combinations are left alone. */
export function matchShortcut(e: KeyLike): ShortcutAction | null {
  if (!(e.ctrlKey || e.metaKey) || e.altKey) return null
  const key = e.key.toLowerCase()
  if (!e.shiftKey && key in VIEW_KEYS) return { type: 'view', view: VIEW_KEYS[key] }
  if (!e.shiftKey && key === 'k') return { type: 'palette' }
  if (!e.shiftKey && key === 'n') return { type: 'new-chat' }
  if (!e.shiftKey && key === 'b') return { type: 'toggle-sidebar' }
  if (!e.shiftKey && key === 'l') return { type: 'focus-composer' }
  if (key === '/' || key === '?') return { type: 'show-help' }
  return null
}

export const SHORTCUT_HELP: { keys: string; what: string }[] = [
  { keys: 'Ctrl + K', what: 'Command palette: jump to any page or chat' },
  ...VIEW_LIST.slice(0, 9).map((v, i) => ({ keys: `Ctrl + ${i + 1}`, what: v.label })),
  { keys: 'Ctrl + N', what: 'New chat' },
  { keys: 'Ctrl + L', what: 'Jump to the message box' },
  { keys: 'Ctrl + B', what: 'Show or hide the sidebar' },
  { keys: 'Ctrl + S', what: 'Save the open file (Workspace)' },
  { keys: 'Enter / Shift + Enter', what: 'Send / new line in the message box' },
  { keys: '/', what: 'At the start of a message: prompt commands' },
  { keys: 'Ctrl + /', what: 'Show this list' },
]
