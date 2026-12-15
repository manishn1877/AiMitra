import { useState } from 'react'
import { ThumbsUp, ThumbsDown } from 'lucide-react'
import { buildIssueUrl, type Rating } from '../lib/feedback'
import { useFeedbackStore } from '../lib/feedbackStore'

/** Opens an address in the default browser (the Tauri opener when available). */
export async function openExternal(url: string): Promise<void> {
  try {
    const { openUrl } = await import('@tauri-apps/plugin-opener')
    await openUrl(url)
  } catch {
    window.open(url, '_blank', 'noopener')
  }
}

export async function appVersion(): Promise<string> {
  try {
    const { getVersion } = await import('@tauri-apps/api/app')
    return await getVersion()
  } catch {
    return 'unknown'
  }
}

interface Props {
  messageId: string
  reply: string
  question?: string
  model: string
}

/** Thumbs up / down under a reply. Thumbs down offers a GitHub issue draft the person can send or ignore. */
export function ReplyFeedback({ messageId, reply, question, model }: Props) {
  const rating = useFeedbackStore((s) => s.ratings[messageId])
  const rate = useFeedbackStore((s) => s.rate)
  const clear = useFeedbackStore((s) => s.clear)
  const [open, setOpen] = useState(false)
  const [note, setNote] = useState('')
  const [withReply, setWithReply] = useState(false)
  const [withQuestion, setWithQuestion] = useState(false)

  const choose = (r: Rating) => {
    if (rating === r) {
      clear(messageId)
      setOpen(false)
      return
    }
    rate(messageId, r)
    setOpen(r === 'down')
  }

  const report = async () => {
    const url = buildIssueUrl({
      kind: 'bad-reply',
      note,
      appVersion: await appVersion(),
      model,
      reply: withReply ? reply : undefined,
      question: withQuestion ? question : undefined,
    })
    await openExternal(url)
    setOpen(false)
  }

  return (
    <>
      <button
        type="button"
        onClick={() => choose('up')}
        aria-pressed={rating === 'up'}
        aria-label="Good reply"
        title="Good reply"
        className={`btn-ghost p-1.5 hover:bg-slate-200 dark:hover:bg-slate-700 ${rating === 'up' ? 'text-green-600' : ''}`}
      >
        <ThumbsUp className="w-4 h-4" />
      </button>
      <button
        type="button"
        onClick={() => choose('down')}
        aria-pressed={rating === 'down'}
        aria-label="Bad reply"
        title="Bad reply"
        className={`btn-ghost p-1.5 hover:bg-slate-200 dark:hover:bg-slate-700 ${rating === 'down' ? 'text-red-600' : ''}`}
      >
        <ThumbsDown className="w-4 h-4" />
      </button>
      {open && (
        <div className="basis-full mt-2 rounded-lg border border-slate-200 bg-white p-3 text-left text-sm dark:border-slate-700 dark:bg-slate-900">
          <p className="font-medium">Sorry about that. What went wrong?</p>
          <textarea
            value={note}
            onChange={(e) => setNote(e.target.value)}
            rows={2}
            className="input mt-2 w-full text-sm"
            placeholder="Wrong answer, too slow, did not follow my request…"
          />
          <label className="mt-2 flex items-center gap-2 text-xs">
            <input type="checkbox" checked={withQuestion} onChange={(e) => setWithQuestion(e.target.checked)} />
            Include my question in the report
          </label>
          <label className="mt-1 flex items-center gap-2 text-xs">
            <input type="checkbox" checked={withReply} onChange={(e) => setWithReply(e.target.checked)} />
            Include this reply in the report
          </label>
          <p className="mt-2 text-xs text-slate-500">
            This opens a draft issue on GitHub in your browser. Nothing is sent until you press Submit there, and your chat
            stays private unless you tick the boxes above. A GitHub account is needed to submit.
          </p>
          <div className="mt-2 flex gap-2">
            <button type="button" className="btn-primary px-3 py-1 text-xs" onClick={report}>
              Open GitHub draft
            </button>
            <button type="button" className="btn-ghost px-3 py-1 text-xs" onClick={() => setOpen(false)}>
              No thanks
            </button>
          </div>
        </div>
      )}
    </>
  )
}
