import test from 'node:test'
import assert from 'node:assert/strict'
import { matchShortcut, type KeyLike } from './shortcuts'

const key = (k: string, extra: Partial<KeyLike> = {}): KeyLike => ({
  key: k,
  ctrlKey: true,
  metaKey: false,
  shiftKey: false,
  altKey: false,
  ...extra,
})

test('views, new chat, sidebar and help', () => {
  assert.deepEqual(matchShortcut(key('1')), { type: 'view', view: 'chat' })
  assert.deepEqual(matchShortcut(key('3')), { type: 'view', view: 'agent' })
  assert.deepEqual(matchShortcut(key('N')), { type: 'new-chat' })
  assert.deepEqual(matchShortcut(key('b')), { type: 'toggle-sidebar' })
  assert.deepEqual(matchShortcut(key('/')), { type: 'show-help' })
  assert.deepEqual(matchShortcut(key('2', { ctrlKey: false, metaKey: true })), { type: 'view', view: 'workspace' })
})

test('plain keys, alt and shift combinations do nothing', () => {
  assert.equal(matchShortcut(key('1', { ctrlKey: false })), null)
  assert.equal(matchShortcut(key('1', { altKey: true })), null)
  assert.equal(matchShortcut(key('n', { shiftKey: true })), null)
  assert.equal(matchShortcut(key('s')), null)
  assert.equal(matchShortcut(key('9')), null)
})
