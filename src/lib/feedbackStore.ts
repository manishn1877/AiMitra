import { create } from 'zustand'
import { persist } from 'zustand/middleware'
import type { Rating } from './feedback'

interface FeedbackState {
  /** Rating given to each reply, keyed by message id. Stored only on this computer. */
  ratings: Record<string, Rating>
  rate: (messageId: string, rating: Rating) => void
  clear: (messageId: string) => void
}

export const useFeedbackStore = create<FeedbackState>()(
  persist(
    (set) => ({
      ratings: {},
      rate: (messageId, rating) => set((s) => ({ ratings: { ...s.ratings, [messageId]: rating } })),
      clear: (messageId) =>
        set((s) => {
          const next = { ...s.ratings }
          delete next[messageId]
          return { ratings: next }
        }),
    }),
    { name: 'aimitra-feedback', version: 1 },
  ),
)
