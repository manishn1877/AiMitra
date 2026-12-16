import { useCallback, useEffect, useRef, useState } from 'react'
import { getRecognitionCtor, voiceErrorMessage, VOICE_UNSUPPORTED_MESSAGE, type Recognition } from '../lib/voice'

/** Dictation through the system speech service, when the web view offers it. */
export function useVoice(onFinal: (text: string) => void, lang: string) {
  const [listening, setListening] = useState(false)
  const [interim, setInterim] = useState('')
  const [error, setError] = useState<string | null>(null)
  const recRef = useRef<Recognition | null>(null)
  const onFinalRef = useRef(onFinal)
  onFinalRef.current = onFinal
  const supported = getRecognitionCtor() !== null

  const stop = useCallback(() => recRef.current?.stop(), [])

  const start = useCallback(() => {
    const Ctor = getRecognitionCtor()
    if (!Ctor) {
      setError(VOICE_UNSUPPORTED_MESSAGE)
      return
    }
    if (recRef.current) return
    setError(null)
    const rec = new Ctor()
    rec.lang = lang || navigator.language || 'en-US'
    rec.interimResults = true
    rec.continuous = false
    let finalText = ''
    rec.onresult = (e) => {
      let live = ''
      for (let i = 0; i < e.results.length; i += 1) {
        const r = e.results[i]
        if (r.isFinal) finalText += r[0].transcript
        else live += r[0].transcript
      }
      setInterim(live)
    }
    rec.onerror = (e) => setError(voiceErrorMessage(e.error))
    rec.onend = () => {
      recRef.current = null
      setListening(false)
      setInterim('')
      if (finalText.trim()) onFinalRef.current(finalText.trim())
    }
    recRef.current = rec
    try {
      rec.start()
      setListening(true)
    } catch {
      recRef.current = null
      setError(voiceErrorMessage(undefined))
    }
  }, [lang])

  useEffect(() => () => recRef.current?.stop(), [])

  return { supported, listening, interim, error, start, stop }
}
