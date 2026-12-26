/** The sidebar destinations other than Chat. */
import { useState } from 'react'
import type { Session, SupabaseClient } from '@supabase/supabase-js'
import { readReply, shortName } from './api'
import { Reply } from './Reply'
import { STARTER_SKILLS } from '../../src/lib/starterSkills'

export type Theme = 'dark' | 'light'

const RELEASES = 'https://github.com/manishn1877/AiMitra/releases'

export function Workspace() {
  return (
    <>
      <h2>Workspace</h2>
      <p>The file editor, terminal, live preview, agents and offline models work on your own computer, so they are in the desktop app, not on this website.</p>
      <p><a href={RELEASES}>Download AiMitra for desktop</a></p>
    </>
  )
}

export function Library({ db, session }: { db: SupabaseClient; session: Session }) {
  const [text, setText] = useState<string>(session.user.user_metadata.instructions ?? '')
  const [note, setNote] = useState('')
  const save = async () => {
    const { error } = await db.auth.updateUser({ data: { instructions: text.trim() } })
    setNote(error ? error.message : 'Saved. New messages will follow these instructions.')
  }
  return (
    <>
      <h2>Library</h2>
      <p>Tell AiMitra how to answer you, for example “Reply in Hindi” or “I am a beginner, explain slowly”.</p>
      <textarea rows={6} maxLength={2000} aria-label="Your instructions" value={text} onChange={(e) => { setText(e.target.value); setNote('') }} />
      <button className="primary" onClick={() => void save()}>Save instructions</button>
      {note && <p role="status">{note}</p>}
      <h3>Skills</h3>
      <p>Start a message with a skill’s name, for example <code>/debug-error</code> followed by the error.</p>
      <ul>{STARTER_SKILLS.map((s) => <li key={s.name}><code>/{s.name}</code>: {s.description}</li>)}</ul>
    </>
  )
}

export function Compare({ ask }: { ask: (question: string, model: string) => Promise<Response> }) {
  const [question, setQuestion] = useState('')
  const [answers, setAnswers] = useState<{ model: string; text: string }[]>([])
  const [busy, setBusy] = useState(false)

  const run = async () => {
    const q = question.trim()
    if (!q) return
    setBusy(true)
    setAnswers([{ model: 'gemma', text: '' }, { model: 'glm', text: '' }])
    const set = (i: number, answer: { model: string; text: string }) => setAnswers((all) => all.map((a, n) => (n === i ? answer : a)))
    await Promise.all(['gemma', 'glm'].map(async (key, i) => {
      try {
        const res = await ask(q, key)
        const model = shortName(res.headers.get('x-model') ?? key)
        const text = await readReply(res.body!, (t) => set(i, { model, text: t }))
        if (!text) set(i, { model, text: 'The model sent an empty reply.' })
      } catch (e) {
        set(i, { model: key, text: e instanceof Error ? e.message : String(e) })
      }
    }))
    setBusy(false)
  }

  return (
    <>
      <h2>Tools: compare models</h2>
      <p>Ask one question and read two answers side by side. This counts as two messages and is not saved.</p>
      <textarea rows={3} maxLength={8000} aria-label="Question" value={question} onChange={(e) => setQuestion(e.target.value)} />
      <button className="primary" disabled={busy || !question.trim()} onClick={() => void run()}>Compare</button>
      <div className="compare">
        {answers.map((a, i) => (
          <article key={i}>
            <h3>{a.model}</h3>
            <div className="message assistant">{a.text ? <Reply text={a.text} /> : '…'}</div>
          </article>
        ))}
      </div>
    </>
  )
}

export function Settings({ db, session, theme, setTheme, usage, download }: {
  db: SupabaseClient
  session: Session
  theme: Theme
  setTheme: (t: Theme) => void
  usage: string
  download: () => void
}) {
  return (
    <>
      <h2>Settings</h2>
      <h3>Appearance</h3>
      <select aria-label="Theme" value={theme} onChange={(e) => setTheme(e.target.value as Theme)}>
        <option value="dark">Dark</option>
        <option value="light">Light</option>
      </select>
      <h3>Usage</h3>
      <p>{usage || 'Each account has 50 messages in total. Your count appears after your next message.'}</p>
      <h3>Your data</h3>
      <button className="outline" onClick={download}>Download my chats</button>
      <h3>Account</h3>
      <p>{session.user.email}</p>
      <button className="outline" onClick={() => void db.auth.signOut()}>Sign out</button>
    </>
  )
}
