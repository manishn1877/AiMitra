// Keyboard shortcuts for the main window. Kept as plain data + one matcher so they are testable
// and the help dialog always lists exactly what works.

export type ShortcutAction =
  | { type: 'view'; view: 'chat' | 'workspace' | 'agent' | 'models' | 'settings' }
  | { type: 'new-chat' }
  | { type: 'toggle-sidebar' }
  | { type: 'show-help' }

export interface KeyLike {
  key: string
  ctrlKey: boolean
  metaKey: boolean
  shiftKey: boolean
  altKey: boolean
}

const VIEW_KEYS: Record<string, 'chat' | 'workspace' | 'agent' | 'models' | 'settings'> = {
  '1': 'chat',
  '2': 'workspace',
  '3': 'agent',
  '4': 'models',
  '5': 'settings',
}

/** Ctrl (or Cmd on macOS) plus a key. Shift/Alt combinations are left alone. */
export function matchShortcut(e: KeyLike): ShortcutAction | null {
  if (!(e.ctrlKey || e.metaKey) || e.altKey) return null
  const key = e.key.toLowerCase()
  if (!e.shiftKey && key in VIEW_KEYS) return { type: 'view', view: VIEW_KEYS[key] }
  if (!e.shiftKey && key === 'n') return { type: 'new-chat' }
  if (!e.shiftKey && key === 'b') return { type: 'toggle-sidebar' }
  if (key === '/' || key === '?') return { type: 'show-help' }
  return null
}

export const SHORTCUT_HELP: { keys: string; what: string }[] = [
  { keys: 'Ctrl + 1', what: 'Chat' },
  { keys: 'Ctrl + 2', what: 'Workspace' },
  { keys: 'Ctrl + 3', what: 'Agent' },
  { keys: 'Ctrl + 4', what: 'Models' },
  { keys: 'Ctrl + 5', what: 'Settings' },
  { keys: 'Ctrl + N', what: 'New chat' },
  { keys: 'Ctrl + B', what: 'Show or hide the sidebar' },
  { keys: 'Ctrl + S', what: 'Save the open file (Workspace)' },
  { keys: 'Enter / Shift + Enter', what: 'Send / new line in the message box' },
  { keys: 'Ctrl + /', what: 'Show this list' },
]
