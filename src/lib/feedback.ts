export const REPO = 'manishn1877/AiMitra'

/** GitHub rejects very long URLs, so the draft is kept well below the limit. */
const MAX_EXCERPT = 1500
const MAX_NOTE = 1000

export interface IssueDraftInput {
  kind: 'bad-reply' | 'feedback'
  note: string
  appVersion: string
  model?: string
  /** Only set when the person ticked "include the reply". */
  reply?: string
  /** Only set when the person ticked "include my question". */
  question?: string
}

function clip(text: string, max: number): string {
  const t = text.trim()
  return t.length > max ? `${t.slice(0, max)}\n… (shortened)` : t
}

/** Builds the pre-filled GitHub "new issue" address. Nothing is sent until the person submits it on GitHub. */
export function buildIssueUrl(input: IssueDraftInput): string {
  const title = input.kind === 'bad-reply' ? 'Reply quality: ' : 'Feedback: '
  const lines = [
    input.kind === 'bad-reply' ? '## What went wrong' : '## Feedback',
    clip(input.note, MAX_NOTE) || '(please describe)',
    '',
    '## Details',
    `- AiMitra version: ${input.appVersion}`,
    `- Model: ${input.model || 'unknown'}`,
  ]
  if (input.question) lines.push('', '## My question', '```', clip(input.question, MAX_EXCERPT), '```')
  if (input.reply) lines.push('', '## The reply', '```', clip(input.reply, MAX_EXCERPT), '```')
  const params = new URLSearchParams({
    title: title + clip(input.note, 60).split('\n')[0],
    body: lines.join('\n'),
    labels: input.kind === 'bad-reply' ? 'feedback,model-quality' : 'feedback',
  })
  return `https://github.com/${REPO}/issues/new?${params.toString()}`
}

export type Rating = 'up' | 'down'

export interface FeedbackCounts {
  up: number
  down: number
}

export function countRatings(ratings: Record<string, Rating>): FeedbackCounts {
  let up = 0
  let down = 0
  for (const r of Object.values(ratings)) {
    if (r === 'up') up += 1
    else if (r === 'down') down += 1
  }
  return { up, down }
}
