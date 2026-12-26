import { StrictMode, useEffect, useRef, useState } from 'react'
import { createRoot } from 'react-dom/client'
import { createClient, type Session, type SupabaseClient } from '@supabase/supabase-js'
import { LotusLoader } from '../../src/components/LotusLoader'
import { readReply, recent, shortName } from './api'
import './styles.css'

type Chat = { id: string; title: string }
type Message = { role: 'user' | 'assistant'; content: string; model?: string | null }

const STARTERS = ['Explain an error message', 'Draft a polite email', 'Plan my study week', 'Review a piece of code']

function Splash({ note }: { note?: string }) {
  return (
    <div className="center">
      <LotusLoader size={96} />
      <p>{note ?? 'AiMitra'}</p>
    </div>
  )
}

function SignIn({ db }: { db: SupabaseClient }) {
  const [email, setEmail] = useState('')
  const [password, setPassword] = useState('')
  const [creating, setCreating] = useState(false)
  const [note, setNote] = useState('')
  const [busy, setBusy] = useState(false)
  const submit = async (e: React.FormEvent) => {
    e.preventDefault()
    setBusy(true)
    const { data, error } = creating
      ? await db.auth.signUp({ email, password, options: { emailRedirectTo: location.origin } })
      : await db.auth.signInWithPassword({ email, password })
    setBusy(false)
    setNote(error ? error.message : creating && !data.session ? 'Check your email to confirm the account, then sign in.' : '')
  }
  return (
    <form className="center card" onSubmit={submit}>
      <LotusLoader size={64} animate={false} />
      <h1>{creating ? 'Create your account' : 'Sign in to AiMitra'}</h1>
      <input type="email" required autoComplete="email" placeholder="Email" aria-label="Email" value={email} onChange={(e) => setEmail(e.target.value)} />
      <input type="password" required minLength={8} autoComplete={creating ? 'new-password' : 'current-password'} placeholder="Password (8 or more characters)" aria-label="Password" value={password} onChange={(e) => setPassword(e.target.value)} />
      <button className="primary" disabled={busy}>{creating ? 'Create account' : 'Sign in'}</button>
      <button type="button" className="link" onClick={() => { setCreating(!creating); setNote('') }}>{creating ? 'I already have an account' : 'Create an account'}</button>
      {note && <p role="alert">{note}</p>}
    </form>
  )
}

function Chats({ db, session }: { db: SupabaseClient; session: Session }) {
  const [chats, setChats] = useState<Chat[]>([])
  const [active, setActive] = useState<string | null>(null)
  const [messages, setMessages] = useState<Message[]>([])
  const [input, setInput] = useState('')
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const [menu, setMenu] = useState(false)
  const [mode, setMode] = useState('auto')
  const [usage, setUsage] = useState('')
  const end = useRef<HTMLDivElement>(null)

  const loadChats = async () => {
    const { data, error } = await db.from('conversations').select('id,title').order('created_at', { ascending: false }).limit(100)
    if (error) setError(error.message)
    else setChats(data)
  }
  useEffect(() => void loadChats(), [])
  useEffect(() => {
    end.current?.scrollIntoView()
  }, [messages])

  const open = async (id: string | null) => {
    setActive(id)
    setMenu(false)
    setError('')
    setMessages([])
    if (!id) return
    const { data, error } = await db.from('messages').select('role,content,model').eq('conversation_id', id).order('id')
    if (error) setError(error.message)
    else setMessages(data as Message[])
  }

  const remove = async (chat: Chat) => {
    if (!confirm(`Delete “${chat.title}”?`)) return
    const { error } = await db.from('conversations').delete().eq('id', chat.id)
    if (error) return setError(error.message)
    if (active === chat.id) void open(null)
    void loadChats()
  }

  const download = async () => {
    setError('')
    const all: unknown[] = []
    // Supabase returns at most 1,000 rows at a time.
    for (let from = 0; ; from += 1000) {
      const { data, error } = await db.from('messages').select('conversation_id,role,content,model,created_at,conversations(title)').order('id').range(from, from + 999)
      if (error) return setError(error.message)
      all.push(...data)
      if (data.length < 1000) break
    }
    const link = document.createElement('a')
    link.href = URL.createObjectURL(new Blob([JSON.stringify(all, null, 2)], { type: 'application/json' }))
    link.download = 'aimitra-chats.json'
    link.click()
    setTimeout(() => URL.revokeObjectURL(link.href), 1000)
  }

  const send = async () => {
    const text = input.trim()
    if (!text || busy) return
    setBusy(true)
    setError('')
    const history: Message[] = [...messages, { role: 'user', content: text }]
    try {
      const res = await fetch('/api/chat', {
        method: 'POST',
        headers: { authorization: `Bearer ${(await db.auth.getSession()).data.session?.access_token}`, 'content-type': 'application/json' },
        body: JSON.stringify({ mode, messages: recent(history).map(({ role, content }) => ({ role, content })) }),
      })
      if (!res.ok || !res.body) throw new Error((await res.json().catch(() => null))?.error ?? 'The server did not answer.')
      setInput('')
      setMessages(history)
      const model = res.headers.get('x-model')
      if (res.headers.has('x-used')) setUsage(`${res.headers.get('x-used')} of ${res.headers.get('x-limit')} messages used today`)
      const reply = await readReply(res.body, (content) => setMessages([...history, { role: 'assistant', content, model }]))
      if (!reply) throw new Error('The model sent an empty reply. Please try again.')
      let id = active
      if (!id) {
        const { data, error } = await db.from('conversations').insert({ title: text.slice(0, 120) }).select('id').single()
        if (error) throw new Error(`The reply could not be saved: ${error.message}`)
        id = data.id as string
        setActive(id)
        void loadChats()
      }
      const saved = await db.from('messages').insert([
        { conversation_id: id, role: 'user', content: text },
        { conversation_id: id, role: 'assistant', content: reply, model },
      ])
      if (saved.error) throw new Error(`The reply could not be saved: ${saved.error.message}`)
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e))
    } finally {
      setBusy(false)
    }
  }

  return (
    <div className="app">
      <aside className={menu ? 'open' : ''}>
        <div className="brand"><LotusLoader size={28} animate={false} /> AiMitra</div>
        <button className="primary" disabled={busy} onClick={() => void open(null)}>New chat</button>
        <nav aria-label="Chats">
          {chats.map((c) => (
            <div key={c.id} className={c.id === active ? 'row active' : 'row'}>
              <button disabled={busy} onClick={() => void open(c.id)}>{c.title}</button>
              <button disabled={busy} aria-label={`Delete ${c.title}`} onClick={() => void remove(c)}>×</button>
            </div>
          ))}
        </nav>
        {usage && <p className="muted">{usage}</p>}
        <p className="muted">{session.user.email}</p>
        <button className="link" onClick={() => void download()}>Download my chats</button>
        <button className="link" onClick={() => void db.auth.signOut()}>Sign out</button>
      </aside>
      <main>
        <header><button aria-label="Menu" aria-expanded={menu} onClick={() => setMenu(!menu)}>☰</button> AiMitra</header>
        <section onClick={() => setMenu(false)}>
          {messages.length === 0 && <div className="center"><LotusLoader size={56} animate={false} /><h1>How can I help?</h1>
            <div className="chips">{STARTERS.map((s) => <button key={s} onClick={() => setInput(s + ': ')}>{s}</button>)}</div>
          </div>}
          {messages.map((m, i) => (
            <div key={i} className={`message ${m.role}`}>
              {m.content}
              {m.model && <small>{shortName(m.model)}</small>}
            </div>
          ))}
          {busy && messages.at(-1)?.role !== 'assistant' && <LotusLoader size={24} />}
          {error && <p role="alert">{error}</p>}
          <div ref={end} />
        </section>
        <footer>
          <textarea rows={1} aria-label="Message" placeholder="Message AiMitra…" value={input} onChange={(e) => setInput(e.target.value)}
            onKeyDown={(e) => { if (e.key === 'Enter' && !e.shiftKey && !e.nativeEvent.isComposing) { e.preventDefault(); void send() } }} />
          <select aria-label="Mode" value={mode} onChange={(e) => setMode(e.target.value)}>
            <option value="auto">Auto</option>
            <option value="chat">Chat</option>
            <option value="code">Code</option>
          </select>
          <button className="primary" disabled={busy || !input.trim()} onClick={() => void send()}>Send</button>
          <p className="muted">Messages are processed by Cloudflare Workers AI and saved to your account. AI can be wrong.</p>
        </footer>
      </main>
    </div>
  )
}

function App() {
  const [db, setDb] = useState<SupabaseClient | null>(null)
  const [session, setSession] = useState<Session | null | undefined>(undefined)
  const [error, setError] = useState('')
  useEffect(() => {
    fetch('/api/config')
      .then((r) => r.json())
      .then(({ url, key }) => setDb(createClient(url, key)))
      .catch(() => setError('AiMitra is not set up yet. Please try again later.'))
  }, [])
  useEffect(() => {
    if (!db) return
    const { data } = db.auth.onAuthStateChange((_event, next) => setSession(next))
    return () => data.subscription.unsubscribe()
  }, [db])
  if (!db || session === undefined) return <Splash note={error || undefined} />
  return session ? <Chats key={session.user.id} db={db} session={session} /> : <SignIn db={db} />
}

createRoot(document.getElementById('root')!).render(<StrictMode><App /></StrictMode>)
