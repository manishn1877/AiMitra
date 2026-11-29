import { useState } from 'react'
import { Check, Copy } from 'lucide-react'
import { cn } from '../lib/utils'

interface CopyButtonProps {
  /** The text that is put on the clipboard. */
  text: string
  /** Visible label, for example "Copy code" or "Copy reply". */
  label: string
  className?: string
}

/** A copy button that shows "Copied" for a moment, or "Failed" if the clipboard is blocked. */
export function CopyButton({ text, label, className }: CopyButtonProps) {
  const [state, setState] = useState<'idle' | 'copied' | 'failed'>('idle')

  const copy = async () => {
    try {
      await navigator.clipboard.writeText(text)
      setState('copied')
    } catch {
      setState('failed')
    }
    setTimeout(() => setState('idle'), 1500)
  }

  return (
    <button
      type="button"
      onClick={copy}
      className={cn('inline-flex items-center gap-1 rounded px-2 py-1 text-xs', className)}
      title={label}
      aria-label={label}
    >
      {state === 'copied' ? <Check className="h-3.5 w-3.5" /> : <Copy className="h-3.5 w-3.5" />}
      <span>{state === 'copied' ? 'Copied' : state === 'failed' ? 'Copy failed' : label}</span>
    </button>
  )
}
