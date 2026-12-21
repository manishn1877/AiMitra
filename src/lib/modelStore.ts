import { create } from 'zustand'
import { persist } from 'zustand/middleware'
import { api, type ProviderModels, type ProviderView } from './api'
import { formatRef, parseRef, refAvailable, type ModelRef } from './modelRef'

interface ModelState {
  providers: ProviderView[]
  all: ProviderModels[]
  secretBackend: string
  loading: boolean
  /** "providerId::modelId" of the model used for new messages. */
  selected: string | null
  select: (ref: ModelRef) => void
  refresh: () => Promise<void>
}

export const useModelStore = create<ModelState>()(
  persist(
    (set, get) => ({
      providers: [],
      all: [],
      secretBackend: '',
      loading: false,
      selected: null,
      select: (ref) => set({ selected: formatRef(ref.providerId, ref.model) }),
      refresh: async () => {
        set({ loading: true })
        try {
          const [{ providers, secretBackend }, all] = await Promise.all([api.providers(), api.modelsAll()])
          set({ providers, all, secretBackend })
          // Fall back to the first available model when the saved one disappeared.
          const cur = parseRef(get().selected)
          if (!refAvailable(cur, all)) {
            const first = all.find((p) => p.models.length > 0)
            set({ selected: first ? formatRef(first.providerId, first.models[0].id) : null })
          }
        } catch (err) {
          console.error('Could not load models:', err)
        } finally {
          set({ loading: false })
        }
      },
    }),
    { name: 'aimitra-model', partialize: (s) => ({ selected: s.selected }) },
  ),
)

export function providerNames(providers: ProviderView[]): Record<string, string> {
  return Object.fromEntries(providers.map((p) => [p.id, p.name]))
}
