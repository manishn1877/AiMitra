import test from 'node:test'
import assert from 'node:assert/strict'
import { expandSlash, suggestSlash, SLASH_COMMANDS } from './slashCommands'
import { contextUsage, estimateTokens } from './contextMeter'

test('plain text and unknown commands are not expanded', () => {
  assert.equal(expandSlash('hello'), null)
  assert.equal(expandSlash('/nonsense something'), null)
  assert.equal(expandSlash('path /usr/bin'), null)
})

test('commands expand with and without arguments', () => {
  assert.ok(expandSlash('/fix')!.includes('Find the bug'))
  const withArg = expandSlash('/fix IndexError on line 3')!
  assert.ok(withArg.includes('IndexError on line 3'))
  assert.ok(expandSlash('/FIX')!.includes('Find the bug'))
  assert.ok(expandSlash('/convert rust')!.includes('to rust'))
  assert.ok(expandSlash('/convert')!.includes('Which language'))
  assert.ok(expandSlash('/project todo app')!.includes('todo app'))
})

test('suggestions follow the typed prefix', () => {
  assert.equal(suggestSlash('/').length, SLASH_COMMANDS.length)
  assert.deepEqual(suggestSlash('/re').map((c) => c.name), ['refactor', 'review'])
  assert.deepEqual(suggestSlash('/fix extra'), [])
  assert.deepEqual(suggestSlash('hello'), [])
})

test('context meter levels', () => {
  assert.equal(estimateTokens('abcd'), 1)
  assert.equal(contextUsage(['x'.repeat(400)], 4096).level, 'ok')
  assert.equal(contextUsage(['x'.repeat(14000)], 4096).level, 'warn')
  assert.equal(contextUsage(['x'.repeat(20000)], 4096).level, 'full')
  assert.equal(contextUsage([], 0).limit, 1)
})

test('optimize and commit commands exist and use the argument', () => {
  assert.match(expandSlash('/optimize the loop') ?? '', /faster and lighter[\s\S]*the loop/)
  assert.match(expandSlash('/commit fixed login bug') ?? '', /Conventional Commit[\s\S]*fixed login bug/)
  assert.ok(suggestSlash('/co').some((c) => c.name === 'commit'))
})
