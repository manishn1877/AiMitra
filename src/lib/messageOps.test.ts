import { test } from 'node:test'
import assert from 'node:assert/strict'
import { messagesBefore } from './messageOps'

const list = [{ id: 'a' }, { id: 'b' }, { id: 'c' }]

test('messagesBefore cuts at the message', () => {
  assert.deepEqual(messagesBefore(list, 'b'), [{ id: 'a' }])
  assert.deepEqual(messagesBefore(list, 'a'), [])
})

test('messagesBefore keeps everything for an unknown id', () => {
  assert.equal(messagesBefore(list, 'zzz').length, 3)
})
