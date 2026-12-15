import { useEffect, useState } from 'react'
import { formatElapsed } from '../lib/elapsed'

/** Petal angle (degrees when fully open), draw order back to front, and animation delay. */
const PETALS = [
  { r: -62, d: '0.30s', fill: 'url(#lotus-side-l)' },
  { r: 62, d: '0.30s', fill: 'url(#lotus-side-r)' },
  { r: -30, d: '0.15s', fill: 'url(#lotus-mid-l)' },
  { r: 30, d: '0.15s', fill: 'url(#lotus-mid-r)' },
  { r: 0, d: '0s', fill: 'url(#lotus-centre)' },
]

/**
 * The AiMitra lotus, drawn in SVG. With `animate` the petals open and close slowly;
 * the page's reduced-motion setting stops the movement.
 */
export function LotusLoader({ size = 40, animate = true }: { size?: number; animate?: boolean }) {
  return (
    <svg width={size} height={size} viewBox="-14 0 128 100" role="img" aria-label="AiMitra lotus" className="flex-shrink-0">
      <defs>
        <linearGradient id="lotus-centre" x1="0" y1="0" x2="0" y2="1">
          <stop offset="0" stopColor="#ff7a93" />
          <stop offset="1" stopColor="#c23b9f" />
        </linearGradient>
        <linearGradient id="lotus-mid-l" x1="0" y1="0" x2="1" y2="1">
          <stop offset="0" stopColor="#ff5f8f" />
          <stop offset="1" stopColor="#a63bb0" />
        </linearGradient>
        <linearGradient id="lotus-mid-r" x1="1" y1="0" x2="0" y2="1">
          <stop offset="0" stopColor="#ff6f8c" />
          <stop offset="1" stopColor="#b13aa8" />
        </linearGradient>
        <linearGradient id="lotus-side-l" x1="0" y1="0" x2="1" y2="1">
          <stop offset="0" stopColor="#e23fa0" />
          <stop offset="1" stopColor="#7b2fb3" />
        </linearGradient>
        <linearGradient id="lotus-side-r" x1="1" y1="0" x2="0" y2="1">
          <stop offset="0" stopColor="#c43ba6" />
          <stop offset="1" stopColor="#6a2fb0" />
        </linearGradient>
      </defs>
      {PETALS.map((p, i) => (
        <g key={i} transform="translate(50 88)">
          <path
            d="M0 0 C-17 -18 -15 -48 0 -72 C15 -48 17 -18 0 0 Z"
            fill={p.fill}
            stroke="white"
            strokeWidth="1.5"
            className={animate ? 'lotus-petal' : undefined}
            style={{ ['--r' as string]: `${p.r}deg`, ['--d' as string]: p.d, transform: animate ? undefined : `rotate(${p.r}deg)` }}
          />
        </g>
      ))}
    </svg>
  )
}

/** Counts up from 0:00 for as long as it is on screen. */
export function ElapsedTimer({ className }: { className?: string }) {
  const [ms, setMs] = useState(0)
  useEffect(() => {
    const start = Date.now()
    const id = window.setInterval(() => setMs(Date.now() - start), 500)
    return () => window.clearInterval(id)
  }, [])
  return (
    <span className={className} role="timer" aria-label={`Elapsed time ${formatElapsed(ms)}`}>
      {formatElapsed(ms)}
    </span>
  )
}
