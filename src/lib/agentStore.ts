import { create } from 'zustand'
import { persist } from 'zustand/middleware'
import type { AgentRunRecord } from './agent'

const MAX_RUNS = 20
const MAX_LOG_LINES = 60

interface AgentHistory {
  runs: AgentRunRecord[]
  start: (run: AgentRunRecord) => void
  update: (id: string, patch: Partial<AgentRunRecord>) => void
  addLog: (id: string, line: string) => void
  clear: () => void
}

/** Past agent runs (what was asked, what happened) so the user can always review them. */
export const useAgentStore = create<AgentHistory>()(
  persist(
    (set) => ({
      runs: [],
      start: (run) => set((s) => ({ runs: [run, ...s.runs].slice(0, MAX_RUNS) })),
      update: (id, patch) => set((s) => ({ runs: s.runs.map((r) => (r.id === id ? { ...r, ...patch } : r)) })),
      addLog: (id, line) =>
        set((s) => ({
          runs: s.runs.map((r) => (r.id === id ? { ...r, log: [...r.log, line].slice(-MAX_LOG_LINES) } : r)),
        })),
      clear: () => set({ runs: [] }),
    }),
    { name: 'aimitra-agent-runs', version: 1 },
  ),
)
