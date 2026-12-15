import { useState, useCallback, useRef } from 'react'
import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import { createBatcher } from '../lib/batcher'

export interface ChatTurn {
  role: 'user' | 'assistant'
  content: string
}

export interface ChatResult {
  text: string
  tokens: number
  generationMs: number
  tokensPerSecond: number
  stopped: boolean
}

let requestCounter = 0

/**
 * Streams a reply from the local model. Tokens arrive as `chat:token` events while the
 * `chat_stream` command runs; Stop ends the reply early and keeps the text received so far.
 */
export function useChat() {
  const [isGenerating, setIsGenerating] = useState(false)
  const [streamingText, setStreamingText] = useState('')
  const [error, setError] = useState<string | null>(null)
  const busyRef = useRef(false)

  const send = useCallback(async (messages: ChatTurn[], instructions?: string): Promise<ChatResult | null> => {
    if (busyRef.current) return null
    busyRef.current = true
    setIsGenerating(true)
    setStreamingText('')
    setError(null)

    requestCounter += 1
    const requestId = `req-${Date.now()}-${requestCounter}`
    let unlisten: (() => void) | null = null
    // Tokens are applied to the screen in batches (about 15 times a second), not one by one.
    const batcher = createBatcher((text) => setStreamingText((prev) => prev + text))

    try {
      // Listen before invoking so the first tokens are never missed.
      unlisten = await listen<{ requestId: string; text: string }>('chat:token', (event) => {
        if (event.payload.requestId === requestId) {
          batcher.push(event.payload.text)
        }
      })
      return await invoke<ChatResult>('chat_stream', { requestId, messages, instructions: instructions?.trim() || undefined })
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err))
      return null
    } finally {
      batcher.cancel()
      unlisten?.()
      busyRef.current = false
      setIsGenerating(false)
      setStreamingText('')
    }
  }, [])

  const stop = useCallback(() => {
    invoke('stop_chat').catch((err) => console.error('Stop failed:', err))
  }, [])

  const clearError = useCallback(() => setError(null), [])

  return { send, stop, isGenerating, streamingText, error, clearError }
}
