import { create } from 'zustand'
import { persist } from 'zustand/middleware'

interface PrefsState {
  /** After each reply, open its code in VS Code. */
  autoOpenEditor: boolean
  /** After each reply, run its Python/JavaScript code and show the output in the chat. */
  autoRunCode: boolean
  /** Send a spoken message without pressing Send. */
  voiceAutoSend: boolean
  /** Extra instructions added to every chat (tone, language, coding style). */
  customInstructions: string
  /** Language used for dictation. */
  voiceLang: string
  setVoiceLang: (value: string) => void
  setCustomInstructions: (value: string) => void
  /** Read each finished reply aloud. */
  readAloud: boolean
  setVoiceAutoSend: (value: boolean) => void
  setReadAloud: (value: boolean) => void
  setAutoOpenEditor: (value: boolean) => void
  setAutoRunCode: (value: boolean) => void
}

export const usePrefs = create<PrefsState>()(
  persist(
    (set) => ({
      autoOpenEditor: false,
      autoRunCode: false,
      voiceAutoSend: false,
      customInstructions: '',
      voiceLang: 'en-IN',
      setVoiceLang: (value) => set({ voiceLang: value }),
      setCustomInstructions: (value) => set({ customInstructions: value.slice(0, 2000) }),
      readAloud: false,
      setVoiceAutoSend: (value) => set({ voiceAutoSend: value }),
      setReadAloud: (value) => set({ readAloud: value }),
      setAutoOpenEditor: (value) => set({ autoOpenEditor: value }),
      setAutoRunCode: (value) => set({ autoRunCode: value }),
    }),
    { name: 'aimitra-prefs', version: 1 },
  ),
)
