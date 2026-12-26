import { test } from 'node:test'
import assert from 'node:assert/strict'
import worker, { pickMode, type Env } from './index'

let ran: any
const env: Env = {
  AI: { run: async (_m, input) => ((ran = input), new ReadableStream({ start: (c) => c.close() })) },
  SUPABASE_URL: 'https://db.test',
  SUPABASE_PUBLISHABLE_KEY: 'public',
  MESSAGE_LIMIT: '2',
}
const ask = (body: unknown, token?: string) =>
  worker.fetch(new Request('https://app.test/api/chat', { method: 'POST', body: JSON.stringify(body), headers: token ? { authorization: `Bearer ${token}` } : {} }), env)
const hello = { messages: [{ role: 'user', content: 'hi' }] }
const database = (status: number, count = 1) => {
  globalThis.fetch = async () => new Response(String(count), { status })
}

test('refuses a caller who is not signed in, without spending the model', async () => {
  ran = undefined
  assert.equal((await ask(hello)).status, 401)
  database(401)
  assert.equal((await ask(hello, 'forged')).status, 401)
  assert.equal(ran, undefined)
})

test('refuses a system message and oversized input', async () => {
  assert.equal((await ask({ messages: [{ role: 'system', content: 'x' }] }, 't')).status, 400)
  assert.equal((await ask({ messages: [{ role: 'user', content: 'x'.repeat(24_001) }] }, 't')).status, 400)
})

test('enforces the message limit', async () => {
  database(200, 3)
  assert.equal((await ask(hello, 't')).status, 429)
})

test('streams a reply for a signed-in user', async () => {
  database(200, 1)
  const res = await ask(hello, 't')
  assert.equal(res.headers.get('content-type'), 'text/event-stream')
  assert.equal(ran.messages[0].role, 'system')
})

test('auto mode routes code and chat differently', () => {
  const pick = (content: string) => pickMode('auto', [{ role: 'user', content }])
  assert.equal(pick('Why does this throw?\n```js\nfoo()\n```'), 'code')
  assert.equal(pick('I get a python traceback'), 'code')
  assert.equal(pick('Draft a polite email to my teacher'), 'chat')
  assert.equal(pickMode('chat', [{ role: 'user', content: 'python' }]), 'chat')
})

test('falls back to the other model and names the one that answered', async () => {
  database(200, 1)
  const tried: string[] = []
  const flaky: Env = {
    ...env,
    AI: {
      run: async (model) => {
        tried.push(model)
        if (tried.length === 1) throw new Error('capacity')
        return new ReadableStream({ start: (c) => c.close() })
      },
    },
  }
  const request = () => new Request('https://app.test/api/chat', { method: 'POST', body: JSON.stringify(hello), headers: { authorization: 'Bearer t' } })
  const res = await worker.fetch(request(), flaky)
  assert.equal(res.status, 200)
  assert.equal(tried.length, 2)
  assert.equal(res.headers.get('x-model'), tried[1])
  assert.equal(res.headers.get('x-used'), '1')

  const down: Env = { ...env, AI: { run: async () => Promise.reject(new Error('down')) } }
  assert.equal((await worker.fetch(request(), down)).status, 503)
})

test('a named model is used alone, and saved instructions follow the system prompt', async () => {
  database(200, 1)
  const res = await ask({ ...hello, model: 'glm', instructions: 'Reply in Hindi' }, 't')
  assert.match(res.headers.get('x-model')!, /glm/)
  assert.match(ran.messages[0].content, /AiMitra[\s\S]*Reply in Hindi/)
  const unknown = await ask({ ...hello, model: '__proto__' }, 't')
  assert.match(unknown.headers.get('x-model')!, /gemma/)
})
