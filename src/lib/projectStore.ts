import { create } from 'zustand'
import { persist } from 'zustand/middleware'
import { invoke } from '@tauri-apps/api/core'

export interface ProjectSummary {
  root: string
  name: string
  files: number
  chunks: number
  bytes: number
  languages: [string, number][]
  frameworks: string[]
  keyFiles: string[]
  skipped: number
  truncated: boolean
}

export interface ProjectContext {
  context: string
  references: string[]
}

interface ProjectState {
  /** The folder the user picked. Remembered between launches; it is indexed again on start. */
  dir: string | null
  summary: ProjectSummary | null
  busy: boolean
  error: string | null
  open: (dir: string) => Promise<void>
  refresh: () => Promise<void>
  clear: () => Promise<void>
  restore: () => Promise<void>
}

export const useProjectStore = create<ProjectState>()(
  persist(
    (set, get) => ({
      dir: null,
      summary: null,
      busy: false,
      error: null,

      open: async (dir) => {
        set({ busy: true, error: null })
        try {
          const summary = await invoke<ProjectSummary>('index_project', { dir })
          set({ dir, summary, busy: false })
        } catch (err) {
          set({ busy: false, error: String(err) })
        }
      },

      refresh: async () => {
        if (!get().summary) return
        try {
          const result = await invoke<{ summary: ProjectSummary }>('refresh_project')
          set({ summary: result.summary })
        } catch (err) {
          set({ error: String(err) })
        }
      },

      clear: async () => {
        set({ dir: null, summary: null, error: null })
        try {
          await invoke('clear_project')
        } catch {
          // Nothing to clean up if the backend is not reachable.
        }
      },

      restore: async () => {
        const { dir, summary, busy } = get()
        if (dir && !summary && !busy) await get().open(dir)
      },
    }),
    { name: 'aimitra-project', version: 1, partialize: (state) => ({ dir: state.dir }) },
  ),
)

/** Relevant project code for a question, or null when no project is selected. */
export async function fetchProjectContext(query: string): Promise<ProjectContext | null> {
  if (!useProjectStore.getState().summary) return null
  try {
    // Pick up files that changed since the last question (cheap: only changed files are re-read).
    await useProjectStore.getState().refresh()
    return await invoke<ProjectContext | null>('project_context', { query, maxChars: 3000 })
  } catch {
    return null
  }
}
