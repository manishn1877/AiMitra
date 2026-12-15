import test from 'node:test'
import assert from 'node:assert/strict'
import { friendlyError } from './friendlyError'
import { STARTER_PROMPTS, TIPS, dayNumber, pickStarters, pickTip } from './starterPrompts'
import { expandSlash } from './slashCommands'

test('common failures get a kind title and a next step', () => {
  const cases: [string, string][] = [
    ['HTTP 400: request (4500 tokens) exceeds the available context size (4096 tokens)', 'too long'],
    ['error sending request for url (http://127.0.0.1:8081/v1/chat/completions): tcp connect error: Connection refused (os error 10061)', 'not responding'],
    ['A reply is already being generated. Press Stop first.', 'One reply at a time'],
    ['No model is loaded', 'No model'],
    ['std::bad_alloc', 'out of memory'],
    ['Only one usage of each socket address (os error 10048)', 'port'],
    ['no space left on device', 'disk is full'],
    ['SHA-256 mismatch', 'did not check out'],
  ]
  for (const [raw, expect] of cases) {
    const f = friendlyError(raw)
    assert.ok(f.title.toLowerCase().includes(expect.toLowerCase()), `${raw} -> ${f.title}`)
    assert.ok(f.hint.length > 20)
    assert.equal(f.raw, raw)
  }
})

test('unknown errors still produce a helpful message and keep the details', () => {
  const f = friendlyError('weird failure 42')
  assert.equal(f.title, 'Something went wrong')
  assert.equal(f.raw, 'weird failure 42')
  assert.equal(friendlyError('').raw, '')
})

test('starter prompts rotate by day and never run out', () => {
  assert.equal(pickStarters(0).length, 4)
  assert.notDeepEqual(pickStarters(0), pickStarters(1))
  for (const d of [-5, 0, 1, 7, 20000]) {
    const picks = pickStarters(d)
    assert.equal(new Set(picks).size, 4)
    picks.forEach((p) => assert.ok(STARTER_PROMPTS.includes(p)))
  }
  assert.ok(TIPS.includes(pickTip(-3)))
  assert.equal(dayNumber(86_400_000 * 3 + 5), 3)
})

test('every starter that starts with / is a real slash command', () => {
  for (const p of STARTER_PROMPTS.filter((s) => s.startsWith('/'))) {
    assert.notEqual(expandSlash(p), null, p)
  }
})
