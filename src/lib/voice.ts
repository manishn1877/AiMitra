/** Text suitable for reading aloud: code blocks, markup and links are dropped. */
export function speechText(markdown: string): string {
  return markdown
    .replace(/```[\s\S]*?(```|$)/g, ' (code omitted) ')
    .replace(/`([^`]*)`/g, '$1')
    .replace(/!\[[^\]]*\]\([^)]*\)/g, '')
    .replace(/\[([^\]]*)\]\([^)]*\)/g, '$1')
    .replace(/^#{1,6}\s*/gm, '')
    .replace(/[*_~>|]/g, '')
    .replace(/^\s*[-+]\s+/gm, '')
    .replace(/\s+/g, ' ')
    .trim()
}

// The browser's speech API has no shipped TypeScript types; only what is used is described.
interface RecognitionLike {
  lang: string
  interimResults: boolean
  continuous: boolean
  onresult: ((e: { results: ArrayLike<ArrayLike<{ transcript: string }> & { isFinal: boolean }> }) => void) | null
  onerror: ((e: { error?: string }) => void) | null
  onend: (() => void) | null
  start(): void
  stop(): void
}
export type RecognitionCtor = new () => RecognitionLike
export type Recognition = RecognitionLike

export function getRecognitionCtor(): RecognitionCtor | null {
  const w = globalThis as unknown as { SpeechRecognition?: RecognitionCtor; webkitSpeechRecognition?: RecognitionCtor }
  return w.SpeechRecognition ?? w.webkitSpeechRecognition ?? null
}

export function canSpeak(): boolean {
  return typeof globalThis !== 'undefined' && 'speechSynthesis' in globalThis
}

/** Short, plain explanation for a speech error code. */
export function voiceErrorMessage(code: string | undefined): string {
  switch (code) {
    case 'not-allowed':
    case 'service-not-allowed':
      return 'Microphone access was blocked. Allow the microphone for AiMitra in Windows Settings > Privacy > Microphone.'
    case 'no-speech':
      return 'No speech was heard. Try again a little closer to the microphone.'
    case 'audio-capture':
      return 'No microphone was found.'
    case 'network':
      return 'Voice typing needs the system speech service, which needs internet on this computer. Typing still works offline.'
    default:
      return 'Voice typing did not work on this computer. You can still type.'
  }
}

/** Reads text aloud with the system voice (works offline with installed voices). */
export function speak(markdown: string): void {
  if (!canSpeak()) return
  const text = speechText(markdown)
  if (!text) return
  window.speechSynthesis.cancel()
  const u = new SpeechSynthesisUtterance(text.slice(0, 3000))
  u.lang = navigator.language || 'en-US'
  window.speechSynthesis.speak(u)
}

export function stopSpeaking(): void {
  if (canSpeak()) window.speechSynthesis.cancel()
}

/** Languages offered for dictation (BCP-47 codes understood by the system speech service). */
export const VOICE_LANGUAGES: { code: string; label: string }[] = [
  { code: 'en-IN', label: 'English (India)' },
  { code: 'en-US', label: 'English (US)' },
  { code: 'en-GB', label: 'English (UK)' },
  { code: 'hi-IN', label: 'हिन्दी (Hindi)' },
  { code: 'bn-IN', label: 'বাংলা (Bengali)' },
  { code: 'ta-IN', label: 'தமிழ் (Tamil)' },
  { code: 'te-IN', label: 'తెలుగు (Telugu)' },
  { code: 'mr-IN', label: 'मराठी (Marathi)' },
  { code: 'es-ES', label: 'Español' },
  { code: 'fr-FR', label: 'Français' },
  { code: 'de-DE', label: 'Deutsch' },
]

export function isKnownVoiceLanguage(code: string): boolean {
  return VOICE_LANGUAGES.some((l) => l.code === code)
}

/** Shown when this computer's web view has no speech recognition at all. */
export const VOICE_UNSUPPORTED_MESSAGE =
  'Voice typing is not built into this computer\'s web view. Use Windows voice typing instead: click the message box and press Win + H, then speak. (It may need internet on Windows 10.)'
