/** The web version's only server code: it checks who is asking, counts the message and calls the model. */
export interface Env {
  AI: { run(model: string, input: unknown): Promise<ReadableStream> }
  SUPABASE_URL: string
  SUPABASE_PUBLISHABLE_KEY: string
  MESSAGE_LIMIT: string
}

/** Both are on Workers AI. Each is the other's backup, so one failing does not end the chat. */
const FLASH = '@cf/zai-org/glm-4.7-flash'
const GEMMA = '@cf/google/gemma-4-26b-a4b-it'

export type Mode = 'chat' | 'code'

/** The only models a caller may name, for comparing them. */
const CHOICES: Record<string, string> = { gemma: GEMMA, glm: FLASH }
const MAX_INSTRUCTIONS = 2_000

const ROUTES: Record<Mode, { models: string[]; prompt: string }> = {
  chat: { models: [GEMMA, FLASH], prompt: 'You are AiMitra, a helpful assistant.' },
  code: {
    models: [FLASH, GEMMA],
    prompt: 'You are AiMitra, a careful programming assistant. Put code in fenced blocks. You cannot run code, so never say you have.',
  },
}

const CODE_SIGNS = /```|\b(stack ?trace|traceback|exception|compile|refactor|debug|typescript|javascript|python|rust|sql|regex|segfault)\b|\w+\(\)|[{};]\s*$|^\s*(import|def|fn|const|let|class|SELECT)\s/im

/** Auto mode: decides from the newest message alone, with no extra model call. */
export function pickMode(requested: unknown, messages: Message[]): Mode {
  if (requested === 'chat' || requested === 'code') return requested
  return CODE_SIGNS.test(messages.at(-1)!.content) ? 'code' : 'chat'
}

const MAX_MESSAGES = 20
const MAX_CHARS = 24_000

type Message = { role: 'user' | 'assistant'; content: string }

const fail = (status: number, error: string) => Response.json({ error }, { status })

/** Only user and assistant turns are accepted, so a caller cannot replace the system prompt. */
export function parseMessages(body: unknown): Message[] | null {
  const list = (body as { messages?: unknown } | null)?.messages
  if (!Array.isArray(list) || list.length === 0 || list.length > MAX_MESSAGES) return null
  let size = 0
  const out: Message[] = []
  for (const m of list) {
    if ((m?.role !== 'user' && m?.role !== 'assistant') || typeof m.content !== 'string') return null
    size += m.content.length
    out.push({ role: m.role, content: m.content })
  }
  return size <= MAX_CHARS && out.at(-1)!.role === 'user' ? out : null
}

async function chat(request: Request, env: Env): Promise<Response> {
  const authorization = request.headers.get('authorization') ?? ''
  if (!authorization.startsWith('Bearer ')) return fail(401, 'Please sign in.')

  let messages: Message[] | null = null
  let requested: unknown
  let picked: unknown
  let instructions: unknown
  try {
    const body = (await request.json()) as { mode?: unknown; model?: unknown; instructions?: unknown } | null
    requested = body?.mode
    picked = body?.model
    instructions = body?.instructions
    messages = parseMessages(body)
  } catch {
    /* handled below */
  }
  if (!messages) return fail(400, 'That message is too long or not valid. Start a new chat and try again.')

  // Counting goes through the database with the caller's own token, so it also verifies the token.
  const counted = await fetch(`${env.SUPABASE_URL}/rest/v1/rpc/count_message`, {
    method: 'POST',
    headers: { apikey: env.SUPABASE_PUBLISHABLE_KEY, authorization, 'content-type': 'application/json' },
    body: '{}',
  })
  if (counted.status === 401 || counted.status === 403) return fail(401, 'Your session has ended. Please sign in again.')
  if (!counted.ok) return fail(502, 'The database is not available. Try again in a minute.')
  const used = Number(await counted.json())
  if (used > Number(env.MESSAGE_LIMIT)) return fail(429, `You have used all ${env.MESSAGE_LIMIT} messages for this account.`)

  const route = ROUTES[pickMode(requested, messages)]
  // A named model gets no backup, so a comparison never shows the same model twice.
  const chosen = typeof picked === 'string' && Object.hasOwn(CHOICES, picked) ? CHOICES[picked] : undefined
  // The caller's own preferences go after ours. They only shape the caller's own replies.
  const own = typeof instructions === 'string' ? instructions.trim().slice(0, MAX_INSTRUCTIONS) : ''
  const system = own ? `${route.prompt}\nThe user asks you to follow these preferences:\n${own}` : route.prompt
  for (const model of chosen ? [chosen] : route.models) {
    try {
      const stream = await env.AI.run(model, {
        messages: [{ role: 'system', content: system }, ...messages],
        stream: true,
        max_tokens: 2048,
        // Hidden reasoning made a five-word reply cost 40 to 90 times more of the free allowance.
        chat_template_kwargs: { enable_thinking: false },
      })
      return new Response(stream, {
        headers: {
          'content-type': 'text/event-stream',
          'cache-control': 'no-store',
          'x-model': model,
          'x-used': String(used),
          'x-limit': env.MESSAGE_LIMIT,
        },
      })
    } catch (e) {
      // The error is logged without the conversation; the next model is tried.
      console.warn(`model ${model} failed: ${e instanceof Error ? e.message : 'unknown error'}`)
    }
  }
  return fail(503, 'The free AI allowance may be used up for today, or the models are busy. Try again later.')
}

export default {
  async fetch(request: Request, env: Env): Promise<Response> {
    const { pathname } = new URL(request.url)
    if (pathname === '/api/config' && request.method === 'GET') return Response.json({ url: env.SUPABASE_URL, key: env.SUPABASE_PUBLISHABLE_KEY })
    if (pathname === '/api/chat' && request.method === 'POST') return chat(request, env)
    return fail(404, 'Not found.')
  },
}
