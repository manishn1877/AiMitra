import test from 'node:test'
import assert from 'node:assert/strict'
import {
  buildAgentPrompt,
  describeAction,
  isStuck,
  needsApproval,
  parseAction,
  pathProblem,
  truncateObservation,
  type AgentStep,
} from './agent'

test('parses a fenced action block', () => {
  const r = parseAction('Sure.\n```action\n{"tool":"read_file","path":"src/a.py"}\n```')
  assert.deepEqual(r, { ok: true, action: { tool: 'read_file', path: 'src/a.py' } })
})

test('accepts json fences and bare json, and braces inside strings', () => {
  assert.equal(parseAction('```json\n{"tool":"list_dir"}\n```').ok, true)
  const r = parseAction('{"tool":"write_file","path":"a.js","content":"function f() { return \\"}\\" }"}')
  assert.equal(r.ok && r.action.tool === 'write_file' && r.action.content, 'function f() { return "}" }')
})

test('rejects unknown tools and malformed replies', () => {
  assert.equal(parseAction('{"tool":"run_shell","cmd":"rm -rf /"}').ok, false)
  assert.equal(parseAction('no json here').ok, false)
  assert.equal(parseAction('```action\n{"tool": "read_file",}\n```').ok, false)
  assert.equal(parseAction('{"tool":"read_file"}').ok, false)
  assert.equal(parseAction('{"tool":"write_file","path":"a"}').ok, false)
})

test('unsafe paths are refused', () => {
  for (const bad of ['../x', 'a/../../b', '/etc/passwd', 'C:/x', 'a|b']) {
    assert.notEqual(pathProblem(bad), null, bad)
    assert.equal(parseAction(JSON.stringify({ tool: 'read_file', path: bad })).ok, false, bad)
  }
  assert.equal(pathProblem('src/ok.ts'), null)
  assert.equal(parseAction('{"tool":"list_dir","path":"src\\\\lib"}').ok, true)
})

test('only writes need approval', () => {
  assert.equal(needsApproval({ tool: 'write_file', path: 'a', content: '' }), true)
  assert.equal(needsApproval({ tool: 'read_file', path: 'a' }), false)
  assert.equal(needsApproval({ tool: 'finish', summary: '' }), false)
})

test('observations are bounded', () => {
  const t = truncateObservation('x'.repeat(6000))
  assert.ok(t.length < 5200 && t.includes('more characters'))
  assert.equal(truncateObservation('short'), 'short')
})

test('stuck detection needs three identical actions in a row', () => {
  const s = (path: string): AgentStep => ({ action: { tool: 'read_file', path }, result: '' })
  assert.equal(isStuck([s('a'), s('a')]), false)
  assert.equal(isStuck([s('a'), s('b'), s('a')]), false)
  assert.equal(isStuck([s('b'), s('a'), s('a'), s('a')]), true)
})

test('prompt carries the goal, rules, history and the newest result', () => {
  const steps: AgentStep[] = [{ action: { tool: 'list_dir', path: '' }, result: 'index.html\nstyle.css' }]
  const p = buildAgentPrompt('Make the title blue', steps)
  assert.ok(p.includes('GOAL: Make the title blue'))
  assert.ok(p.includes('You cannot run commands'))
  assert.ok(p.includes('Step 1: List folder'))
  assert.ok(p.includes('Latest result in full'))
  assert.ok(buildAgentPrompt('x', []).includes('Start by looking'))
  assert.equal(describeAction({ tool: 'finish', summary: 's' }), 'Finish')
})
