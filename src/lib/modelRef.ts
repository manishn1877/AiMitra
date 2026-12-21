// A model is addressed as "providerId::modelId". Model ids can contain ":" and "/" (e.g.
// "llama3:8b", "meta/llama-3"), so only the FIRST "::" separates the provider.

import type { ModelInfo, ProviderModels } from './api'

export const LOCAL_PROVIDER = 'local'

export interface ModelRef {
  providerId: string
  model: string
}

export function formatRef(providerId: string, model: string): string {
  return `${providerId}::${model}`
}

export function parseRef(ref: string | null | undefined): ModelRef | null {
  if (!ref) return null
  const i = ref.indexOf('::')
  if (i <= 0 || i + 2 >= ref.length) return null
  return { providerId: ref.slice(0, i), model: ref.slice(i + 2) }
}

export interface ModelGroup {
  providerId: string
  providerName: string
  models: ModelInfo[]
  error: string | null
}

/** Provider groups for the model menu: on-device first, then alphabetical; empty groups are
 * kept only when they carry an error (so the user can see why a provider has no models). */
export function groupModels(all: ProviderModels[], names: Record<string, string>): ModelGroup[] {
  return all
    .map((p) => ({
      providerId: p.providerId,
      providerName: names[p.providerId] ?? p.providerId,
      models: [...p.models].sort((a, b) => a.name.localeCompare(b.name)),
      error: p.error,
    }))
    .filter((g) => g.models.length > 0 || g.error)
    .sort((a, b) => {
      if (a.providerId === LOCAL_PROVIDER) return -1
      if (b.providerId === LOCAL_PROVIDER) return 1
      return a.providerName.localeCompare(b.providerName)
    })
}

/** Short label such as "gpt-4o · OpenAI". */
export function modelLabel(ref: ModelRef | null, names: Record<string, string>): string {
  if (!ref) return 'Choose a model'
  const where = names[ref.providerId] ?? ref.providerId
  return ref.providerId === LOCAL_PROVIDER ? ref.model : `${ref.model} · ${where}`
}

/** Does a model still exist in the freshly loaded lists? */
export function refAvailable(ref: ModelRef | null, all: ProviderModels[]): boolean {
  if (!ref) return false
  return all.some((p) => p.providerId === ref.providerId && p.models.some((m) => m.id === ref.model))
}
