import { useState, useCallback, useRef } from 'react'
import { listen } from '@tauri-apps/api/event'
import { createBatcher } from '../lib/batcher'
import { api, type ChatOutcome, type GenParams, type SendArgs, type SendResult } from '../lib/api'

let requestCounter = 0
const newRequestId = () => `req-${Date.now()}-${++requestCounter}`

type SendInput = Omit<SendArgs, 'requestId' | 'now'>

/**
 * Streams replies from any provider. Tokens arrive as `chat:token` events while the command
 * runs; Stop ends the reply early and the text received so far is kept by the backend.
 */
export function useChat() {
  const [isGenerating, setIsGenerating] = useState(false)
  const [streamingText, setStreamingText] = useState('')
  const [error, setError] = useState<string | null>(null)
  const busyRef = useRef(false)
  const currentRequest = useRef<string | null>(null)

  /** Runs `work` while mirroring `chat:token` events for its request id into streamingText. */
  const run = useCallback(async <T,>(work: (requestId: string) => Promise<T>): Promise<T | null> => {
    if (busyRef.current) return null
    busyRef.current = true
    setIsGenerating(true)
    setStreamingText('')
    setError(null)
    const requestId = newRequestId()
    currentRequest.current = requestId
    let unlisten: (() => void) | null = null
    const batcher = createBatcher((text) => setStreamingText((prev) => prev + text))
    try {
      // Listen before invoking so the first tokens are never missed.
      unlisten = await listen<{ requestId: string; text: string }>('chat:token', (e) => {
        if (e.payload.requestId === requestId) batcher.push(e.payload.text)
      })
      return await work(requestId)
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err))
      return null
    } finally {
      batcher.cancel()
      unlisten?.()
      currentRequest.current = null
      busyRef.current = false
      setIsGenerating(false)
      setStreamingText('')
    }
  }, [])

  const send = useCallback(
    (input: SendInput) => run<SendResult>((requestId) => api.chatSend({ ...input, requestId, now: new Date().toISOString() })),
    [run],
  )

  /** A stateless reply that is not stored in any conversation (used by the agents). */
  const sendRaw = useCallback(
    (providerId: string, model: string, messages: { role: string; content: string }[], params?: GenParams) =>
      run<ChatOutcome>((requestId) => api.chatRaw(requestId, providerId, model, messages, params)),
    [run],
  )

  const stop = useCallback(() => {
    const id = currentRequest.current
    if (id) api.chatCancel(id).catch((err) => console.error('Stop failed:', err))
  }, [])

  const clearError = useCallback(() => setError(null), [])

  return { send, sendRaw, stop, isGenerating, streamingText, error, clearError }
}
