import test from 'node:test'
import assert from 'node:assert/strict'
import { createBatcher, type Scheduler } from './batcher'

function fakeScheduler() {
  const pending: { fn: () => void; id: number }[] = []
  let next = 1
  const scheduler: Scheduler = {
    set: (fn) => {
      const id = next++
      pending.push({ fn, id })
      return id
    },
    clear: (h) => {
      const i = pending.findIndex((p) => p.id === h)
      if (i >= 0) pending.splice(i, 1)
    },
  }
  return { scheduler, pending, tick: () => pending.splice(0).forEach((p) => p.fn()) }
}

test('many pushes become one flush per interval', () => {
  const { scheduler, pending, tick } = fakeScheduler()
  const got: string[] = []
  const b = createBatcher((t) => got.push(t), 50, scheduler)
  b.push('a')
  b.push('b')
  b.push('c')
  assert.equal(pending.length, 1)
  assert.deepEqual(got, [])
  tick()
  assert.deepEqual(got, ['abc'])
  b.push('d')
  tick()
  assert.deepEqual(got, ['abc', 'd'])
})

test('flush delivers the rest immediately and nothing is sent twice', () => {
  const { scheduler, pending, tick } = fakeScheduler()
  const got: string[] = []
  const b = createBatcher((t) => got.push(t), 50, scheduler)
  b.push('x')
  b.flush()
  assert.deepEqual(got, ['x'])
  assert.equal(pending.length, 0)
  tick()
  b.flush()
  assert.deepEqual(got, ['x'])
})

test('cancel drops waiting text', () => {
  const { scheduler, tick } = fakeScheduler()
  const got: string[] = []
  const b = createBatcher((t) => got.push(t), 50, scheduler)
  b.push('gone')
  b.cancel()
  tick()
  b.flush()
  assert.deepEqual(got, [])
})
