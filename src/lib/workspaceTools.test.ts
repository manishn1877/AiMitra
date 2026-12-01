import test from 'node:test'
import assert from 'node:assert/strict'
import { appendLog, formatSize, formatWhen, gitStateLabel, joinPath, nameProblem, parentPath } from './workspaceTools'

test('path helpers', () => {
  assert.equal(parentPath('a/b/c.txt'), 'a/b')
  assert.equal(parentPath('c.txt'), '')
  assert.equal(joinPath('', 'x'), 'x')
  assert.equal(joinPath('a', 'x'), 'a/x')
})

test('names are validated', () => {
  assert.equal(nameProblem('ok.txt'), null)
  assert.equal(nameProblem('sub/dir.txt'), null)
  for (const bad of ['', '  ', '../x', 'a//b', 'a:b', 'x.', 'a\\b', 'x'.repeat(101)]) {
    assert.notEqual(nameProblem(bad), null, bad)
  }
})

test('git states read naturally', () => {
  assert.equal(gitStateLabel({ path: 'a', index: ' ', worktree: '?' }), 'New')
  assert.equal(gitStateLabel({ path: 'a', index: ' ', worktree: 'M' }), 'Modified')
  assert.equal(gitStateLabel({ path: 'a', index: 'A', worktree: ' ' }), 'Added')
  assert.equal(gitStateLabel({ path: 'a', index: ' ', worktree: 'D' }), 'Deleted')
})

test('formatting helpers', () => {
  assert.equal(formatSize(10), '10 B')
  assert.equal(formatSize(2048), '2.0 KB')
  assert.equal(formatWhen(1000, 1500), 'just now')
  assert.equal(formatWhen(0, 5 * 60 * 1000), '5 min ago')
})

test('log stays bounded', () => {
  let lines: string[] = []
  for (let i = 0; i < 600; i++) lines = appendLog(lines, String(i))
  assert.equal(lines.length, 500)
  assert.equal(lines[499], '599')
})
