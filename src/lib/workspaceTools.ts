// Small pure helpers for the Workspace tab (kept separate so they can be unit-tested).

export interface WsEntry {
  name: string
  path: string
  isDir: boolean
  size: number
}

export interface GitFile {
  path: string
  index: string
  worktree: string
}

export function parentPath(path: string): string {
  const i = path.lastIndexOf('/')
  return i < 0 ? '' : path.slice(0, i)
}

export function joinPath(dir: string, name: string): string {
  return dir ? `${dir}/${name}` : name
}

/** Why a new file or folder name cannot be used, or null when it is fine. */
export function nameProblem(name: string): string | null {
  const n = name.trim()
  if (!n) return 'Enter a name.'
  if (n.length > 100) return 'That name is too long.'
  if (/[<>:"|?*\\\0]/.test(n)) return 'Names cannot contain < > : " | ? * or \\.'
  if (n.split('/').some((p) => p === '..' || p === '.' || p === '')) return 'Use plain folder and file names.'
  if (n.endsWith('.')) return 'A name cannot end with a dot.'
  return null
}

export function gitStateLabel(file: GitFile): string {
  const code = file.index === '?' || file.worktree === '?' ? '?' : file.worktree !== ' ' ? file.worktree : file.index
  switch (code) {
    case '?':
      return 'New'
    case 'A':
      return 'Added'
    case 'M':
      return 'Modified'
    case 'D':
      return 'Deleted'
    case 'R':
      return 'Renamed'
    default:
      return 'Changed'
  }
}

export function formatSize(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`
  return `${(bytes / 1024 / 1024).toFixed(1)} MB`
}

export function formatWhen(ms: number, now = Date.now()): string {
  const s = Math.max(0, Math.round((now - ms) / 1000))
  if (s < 60) return 'just now'
  if (s < 3600) return `${Math.floor(s / 60)} min ago`
  if (s < 86400) return `${Math.floor(s / 3600)} h ago`
  return new Date(ms).toLocaleDateString()
}

/** Keeps the log panel bounded. */
export function appendLog(lines: string[], line: string, max = 500): string[] {
  const next = [...lines, line]
  return next.length > max ? next.slice(next.length - max) : next
}
