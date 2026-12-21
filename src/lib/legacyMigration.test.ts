import test from 'node:test'
import assert from 'node:assert/strict'
import { BACKUP_KEY, LEGACY_KEY, migrateLegacyChats, parseLegacy } from './legacyMigration'

const payload = JSON.stringify({
  state: {
    conversations: [
      { id: 'a', title: 'One', createdAt: 1, updatedAt: 2, messages: [{ role: 'user', content: 'hi' }, { role: 'assistant', content: 'yo' }, { role: 'system', content: 'drop me' }] },
      { id: 'b', title: 'Empty', messages: [] },
      { nope: true },
      { id: 'c', messages: [{ role: 'user', content: 'q' }] },
    ],
    activeId: 'a',
  },
  version: 1,
})

test('parseLegacy keeps valid chats and filters junk', () => {
  const r = parseLegacy(payload)
  assert.deepEqual(r.map((c) => c.id), ['a', 'c'])
  assert.equal(r[0].messages.length, 2)
  assert.equal(r[1].title, 'Imported chat')
  for (const bad of [null, '', 'not json', '{}', '{"state":{"conversations":5}}']) assert.deepEqual(parseLegacy(bad), [])
})

function fakeStorage(initial: Record<string, string>) {
  const m = new Map(Object.entries(initial))
  return { getItem: (k: string) => m.get(k) ?? null, setItem: (k: string, v: string) => void m.set(k, v), removeItem: (k: string) => void m.delete(k), m }
}

test('migration imports once, keeps a backup, and is a no-op afterwards', async () => {
  const s = fakeStorage({ [LEGACY_KEY]: payload })
  let calls = 0
  const n = await migrateLegacyChats(async (c) => { calls++; return c.length }, s)
  assert.equal(n, 2)
  assert.equal(s.m.has(LEGACY_KEY), false)
  assert.equal(s.m.get(BACKUP_KEY), payload)
  assert.equal(await migrateLegacyChats(async () => { calls++; return 0 }, s), 0)
  assert.equal(calls, 1)
})

test('a failed import leaves the original data untouched', async () => {
  const s = fakeStorage({ [LEGACY_KEY]: payload })
  await assert.rejects(migrateLegacyChats(async () => { throw new Error('db down') }, s))
  assert.equal(s.m.get(LEGACY_KEY), payload)
  assert.equal(s.m.has(BACKUP_KEY), false)
})
