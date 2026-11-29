import { create } from 'zustand'
import { persist } from 'zustand/middleware'

interface PrefsState {
  /** After each reply, open its code in VS Code. */
  autoOpenEditor: boolean
  /** After each reply, run its Python/JavaScript code and show the output in the chat. */
  autoRunCode: boolean
  setAutoOpenEditor: (value: boolean) => void
  setAutoRunCode: (value: boolean) => void
}

export const usePrefs = create<PrefsState>()(
  persist(
    (set) => ({
      autoOpenEditor: false,
      autoRunCode: false,
      setAutoOpenEditor: (value) => set({ autoOpenEditor: value }),
      setAutoRunCode: (value) => set({ autoRunCode: value }),
    }),
    { name: 'aimitra-prefs', version: 1 },
  ),
)
