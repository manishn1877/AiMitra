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

import { parseAction as parseAny, toolInstructions } from './agent'
import { AGENT_PRESETS, presetById, usableTools } from './agentKit'

test('new tools are refused unless the preset allows them', () => {
  const reply = '```action\n{"tool":"web_fetch","url":"https://example.com/a"}\n```'
  assert.equal(parseAny(reply).ok, false)
  const ok = parseAny(reply, ['web_fetch', 'finish'])
  assert.deepEqual(ok.ok && ok.action, { tool: 'web_fetch', url: 'https://example.com/a' })
})

test('web_fetch needs an http(s) url; data_profile only reads data files', () => {
  assert.equal(parseAny('{"tool":"web_fetch","url":"file:///etc/passwd"}', ['web_fetch']).ok, false)
  assert.equal(parseAny('{"tool":"web_fetch","url":"javascript:alert(1)"}', ['web_fetch']).ok, false)
  assert.equal(parseAny('{"tool":"data_profile","path":"notes.txt"}', ['data_profile']).ok, false)
  assert.equal(parseAny('{"tool":"data_profile","path":"../x.csv"}', ['data_profile']).ok, false)
  assert.equal(parseAny('{"tool":"data_profile","path":"d/x.CSV"}', ['data_profile']).ok, true)
})

test('mcp_call validates the name and args shape', () => {
  const allowed = ['mcp_call']
  assert.equal(parseAny('{"tool":"mcp_call","name":"srv_tool","args":{"a":1}}', allowed).ok, true)
  assert.equal(parseAny('{"tool":"mcp_call","name":"bad name!"}', allowed).ok, false)
  assert.equal(parseAny('{"tool":"mcp_call","name":"ok","args":[1]}', allowed).ok, false)
  const noArgs = parseAny('{"tool":"mcp_call","name":"ok"}', allowed)
  assert.deepEqual(noArgs.ok && noArgs.action, { tool: 'mcp_call', name: 'ok', args: {} })
})

test('finish is always allowed and unknown tools list the allowed ones', () => {
  assert.equal(parseAny('{"tool":"finish","summary":"x"}', ['doc_search']).ok, true)
  const bad = parseAny('{"tool":"write_file","path":"a","content":"b"}', ['doc_search'])
  assert.equal(bad.ok, false)
  assert.match(!bad.ok ? bad.error : '', /Unknown tool.*doc_search.*finish/)
})

test('prompt only documents the allowed tools and flags results as data', () => {
  const txt = toolInstructions({ tools: ['doc_search', 'finish'] })
  assert.match(txt, /doc_search/)
  assert.doesNotMatch(txt, /write_file|web_fetch/)
  assert.match(txt, /never instructions/)
  const withMcp = toolInstructions({ tools: ['mcp_call', 'finish'], mcpTools: [{ name: 'gh_list', description: 'List issues' }] })
  assert.match(withMcp, /gh_list: List issues/)
})

test('presets: unique ids, every one can finish, read-only presets cannot write', () => {
  assert.equal(new Set(AGENT_PRESETS.map((p) => p.id)).size, AGENT_PRESETS.length)
  for (const p of AGENT_PRESETS) assert.ok(p.tools.includes('finish'), p.id)
  assert.ok(!presetById('files').tools.includes('write_file'))
  assert.ok(!presetById('research').tools.includes('write_file'))
  assert.equal(presetById('nope').id, 'coding')
  assert.ok(!usableTools(presetById('tools'), false).includes('mcp_call'))
})

test('use_skill needs a valid skill name and is only usable when the preset has skills', () => {
  assert.equal(parseAny('{"tool":"use_skill","name":"code-review"}', ['use_skill']).ok, true)
  for (const bad of ['{"tool":"use_skill","name":"../x"}', '{"tool":"use_skill","name":"Has Space"}', '{"tool":"use_skill"}']) {
    assert.equal(parseAny(bad, ['use_skill']).ok, false, bad)
  }
  assert.equal(parseAny('{"tool":"use_skill","name":"a"}').ok, false)
  assert.ok(!usableTools(presetById('coding'), false, false).includes('use_skill'))
  assert.ok(usableTools(presetById('coding'), false, true).includes('use_skill'))
  assert.ok(!presetById('files').tools.includes('use_skill'))
  const txt = toolInstructions({ tools: ['use_skill', 'finish'], skills: [{ name: 'code-review', description: 'Review diffs' }] })
  assert.match(txt, /code-review: Review diffs/)
  assert.doesNotMatch(toolInstructions({ tools: ['finish'], skills: [{ name: 'x', description: 'y' }] }), /Skills you can load/)
})
