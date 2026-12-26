import { StrictMode, useEffect, useRef, useState } from 'react'
import { createRoot } from 'react-dom/client'
import { createClient, type Session, type SupabaseClient } from '@supabase/supabase-js'
import { FolderCode, Library as LibraryIcon, MessageSquare, Settings as SettingsIcon, Wrench } from 'lucide-react'
import { LotusLoader } from '../../src/components/LotusLoader'
import { readReply, recent, shortName } from './api'
import { Compare, Library, Settings, Workspace, type Theme } from './pages'
import { Reply } from './Reply'
import { STARTER_SKILLS } from '../../src/lib/starterSkills'
import './styles.css'

type Chat = { id: string; title: string }
type Message = { role: 'user' | 'assistant'; content: string; model?: string | null }

const STARTERS = ['Explain an error message', 'Draft a polite email', 'Plan my study week', 'Review a piece of code']

// The same five destinations, in the same order, as the desktop app's sidebar.
const NAV = [['Chat', MessageSquare], ['Workspace', FolderCode], ['Library', LibraryIcon], ['Tools', Wrench], ['Settings', SettingsIcon]] as const
type View = (typeof NAV)[number][0]

const storedTheme = (): Theme => {
  try {
    return localStorage.getItem('theme') === 'light' ? 'light' : 'dark'
  } catch {
    return 'dark'
  }
}

function Splash({ note }: { note?: string }) {
  return (
    <div className="center">
      <LotusLoader size={96} />
      <p>{note ?? 'AiMitra'}</p>
    </div>
  )
}

const PROVIDERS = [['google', 'Google'], ['github', 'GitHub']] as const
type Provider = (typeof PROVIDERS)[number][0]

function SignIn({ db, providers }: { db: SupabaseClient; providers: Provider[] }) {
  const [email, setEmail] = useState('')
  const [password, setPassword] = useState('')
  const [creating, setCreating] = useState(false)
  // A failed Google or GitHub sign-in comes back with the reason in the address.
  const [note, setNote] = useState(() => new URLSearchParams(location.hash.slice(1) || location.search).get('error_description') ?? '')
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
      {PROVIDERS.filter(([id]) => providers.includes(id)).map(([id, name]) => (
        <button key={id} type="button" className="outline" onClick={() => void db.auth.signInWithOAuth({ provider: id, options: { redirectTo: location.origin } }).then(({ error }) => error && setNote(error.message))}>
          Continue with {name}
        </button>
      ))}
      {providers.length > 0 && <p className="muted">or use your email</p>}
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
  const [search, setSearch] = useState('')
  const [view, setView] = useState<View>('Chat')
  const [theme, setTheme] = useState<Theme>(storedTheme)
  useEffect(() => {
    document.documentElement.dataset.theme = theme
    try {
      localStorage.setItem('theme', theme)
    } catch {
      /* the choice then lasts until the page closes */
    }
  }, [theme])
  const end = useRef<HTMLDivElement>(null)

  const loadChats = async () => {
    const { data, error } = await db.from('conversations').select('id,title').order('created_at', { ascending: false }).limit(100)
    if (error) setError(error.message)
    else setChats(data)
  }
  useEffect(() => void loadChats(), [])
  useEffect(() => {
    end.current?.scrollIntoView()
  }, [messages, view])

  const open = async (id: string | null) => {
    setView('Chat')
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

  /** One request to the Worker, with the caller's token and saved instructions. */
  const post = async (mode: string, history: Message[], model?: string, skill = '') => {
    const current = (await db.auth.getSession()).data.session
    const res = await fetch('/api/chat', {
      method: 'POST',
      headers: { authorization: `Bearer ${current?.access_token}`, 'content-type': 'application/json' },
      body: JSON.stringify({ mode, model, instructions: [skill, current?.user.user_metadata.instructions].filter(Boolean).join('\n\n'), messages: recent(history).map(({ role, content }) => ({ role, content })) }),
    })
    if (!res.ok || !res.body) throw new Error((await res.json().catch(() => null))?.error ?? 'The server did not answer.')
    if (res.headers.has('x-used')) setUsage(`${res.headers.get('x-used')} of ${res.headers.get('x-limit')} messages used`)
    return res
  }

  const send = async () => {
    const text = input.trim()
    if (!text || busy) return
    // "/name request" applies that skill to this message only.
    const command = /^\/([a-z0-9-]+)(?:\s+|$)([\s\S]*)/.exec(text)
    const skill = STARTER_SKILLS.find((s) => s.name === command?.[1])
    if (skill && !command![2].trim()) return setError(`Add your request after /${skill.name}.`)
    setBusy(true)
    setError('')
    const history: Message[] = [...messages, { role: 'user', content: text }]
    try {
      const res = await post(mode, history, undefined, skill?.body)
      setInput('')
      setMessages(history)
      const model = res.headers.get('x-model')
      setMessages([...history, { role: 'assistant', content: '', model }])
      const reply = await readReply(res.body!, (content) => setMessages([...history, { role: 'assistant', content, model }]))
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
        <nav aria-label="Main navigation">
          {NAV.map(([label, Icon]) => (
            <button key={label} className={view === label ? 'item active' : 'item'} aria-current={view === label ? 'page' : undefined} onClick={() => { setView(label); setMenu(false) }}>
              <Icon size={18} /> {label}
            </button>
          ))}
        </nav>
        <input type="search" aria-label="Search chats" placeholder="Search chats" value={search} onChange={(e) => setSearch(e.target.value)} />
        <nav className="chats" aria-label="Chats">
          {chats.filter((c) => c.title.toLowerCase().includes(search.trim().toLowerCase())).map((c) => (
            <div key={c.id} className={c.id === active ? 'row active' : 'row'}>
              <button disabled={busy} onClick={() => void open(c.id)}>{c.title}</button>
              <button disabled={busy} aria-label={`Delete ${c.title}`} onClick={() => void remove(c)}>×</button>
            </div>
          ))}
        </nav>
        {usage && <p className="muted">{usage}</p>}
        <p className="muted">{session.user.email}</p>
      </aside>
      <main>
        <header><button aria-label="Menu" aria-expanded={menu} onClick={() => setMenu(!menu)}>☰</button> AiMitra</header>
        {view !== 'Chat' && (
          <section className="page" onClick={() => setMenu(false)}>
            {view === 'Workspace' && <Workspace />}
            {view === 'Library' && <Library db={db} session={session} />}
            {view === 'Tools' && <Compare ask={(q, model) => post('chat', [{ role: 'user', content: q }], model)} />}
            {view === 'Settings' && <Settings db={db} session={session} theme={theme} setTheme={setTheme} usage={usage} download={() => void download()} />}
            {error && <p role="alert">{error}</p>}
          </section>
        )}
        {view === 'Chat' && <>
        <section onClick={() => setMenu(false)}>
          {messages.length === 0 && <div className="center"><LotusLoader size={56} animate={false} /><h1>How can I help?</h1>
            <div className="chips">{STARTERS.map((s) => <button key={s} onClick={() => setInput(s + ': ')}>{s}</button>)}</div>
            <p className="muted">Skills</p>
            <div className="chips">{STARTER_SKILLS.map((s) => <button key={s.name} title={s.description} onClick={() => setInput(`/${s.name} `)}>/{s.name}</button>)}</div>
          </div>}
          {messages.map((m, i) => (
            <div key={i} className={`message ${m.role}`}>
              {!m.content ? <span className="muted">Thinking…</span> : m.role === 'assistant' ? <Reply text={m.content} /> : m.content}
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
        </>}
      </main>
    </div>
  )
}

function App() {
  const [db, setDb] = useState<SupabaseClient | null>(null)
  const [session, setSession] = useState<Session | null | undefined>(undefined)
  const [error, setError] = useState('')
  const [providers, setProviders] = useState<Provider[]>([])
  useEffect(() => {
    fetch('/api/config')
      .then((r) => r.json())
      .then(({ url, key }) => {
        setDb(createClient(url, key))
        // Only offer the sign-in methods that are switched on in Supabase.
        fetch(`${url}/auth/v1/settings`, { headers: { apikey: key } })
          .then((r) => r.json())
          .then(({ external }) => setProviders(PROVIDERS.map(([id]) => id).filter((id) => external?.[id])))
          .catch(() => {})
      })
      .catch(() => setError('AiMitra is not set up yet. Please try again later.'))
  }, [])
  useEffect(() => {
    if (!db) return
    const { data } = db.auth.onAuthStateChange((_event, next) => setSession(next))
    return () => data.subscription.unsubscribe()
  }, [db])
  if (!db || session === undefined) return <Splash note={error || undefined} />
  return session ? <Chats key={session.user.id} db={db} session={session} /> : <SignIn db={db} providers={providers} />
}

createRoot(document.getElementById('root')!).render(<StrictMode><App /></StrictMode>)
