// A rough size estimate so people on small machines can see when a chat is getting too long for
// the model's context window. Real tokenizers differ by model; ~4 characters per token is a
// common approximation for English text and code, so the result is labelled approximate.

export function estimateTokens(text: string): number {
  return Math.ceil(text.length / 4)
}

export interface ContextUsage {
  used: number
  limit: number
  fraction: number
  level: 'ok' | 'warn' | 'full'
}

export function contextUsage(texts: string[], limit: number): ContextUsage {
  const used = texts.reduce((sum, t) => sum + estimateTokens(t) + 4, 0)
  const safeLimit = Math.max(1, limit)
  const fraction = used / safeLimit
  return { used, limit: safeLimit, fraction, level: fraction >= 1 ? 'full' : fraction >= 0.8 ? 'warn' : 'ok' }
}
