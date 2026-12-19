import test from 'node:test'
import assert from 'node:assert/strict'
import { formatRef, groupModels, modelLabel, parseRef, refAvailable } from './modelRef'
import type { ProviderModels } from './api'

test('refs round-trip and only the first :: splits', () => {
  assert.deepEqual(parseRef('ollama::llama3:8b'), { providerId: 'ollama', model: 'llama3:8b' })
  assert.deepEqual(parseRef('or::meta/llama::free'), { providerId: 'or', model: 'meta/llama::free' })
  assert.equal(formatRef('a', 'b'), 'a::b')
  for (const bad of [null, undefined, '', 'nodelimiter', '::x', 'x::']) assert.equal(parseRef(bad as string), null)
})

const m = (providerId: string, id: string) => ({ id, name: id, providerId })
const sample: ProviderModels[] = [
  { providerId: 'openai', models: [m('openai', 'gpt-4o'), m('openai', 'gpt-4')], error: null },
  { providerId: 'local', models: [m('local', 'qwen')], error: null },
  { providerId: 'down', models: [], error: 'refused' },
  { providerId: 'empty', models: [], error: null },
]

test('groups: local first, sorted, errors kept, empty hidden', () => {
  const g = groupModels(sample, { openai: 'OpenAI', down: 'Ollama' })
  assert.deepEqual(g.map((x) => x.providerId), ['local', 'down', 'openai'])
  assert.deepEqual(g[2].models.map((x) => x.id), ['gpt-4', 'gpt-4o'])
  assert.equal(g[1].error, 'refused')
})

test('labels and availability', () => {
  assert.equal(modelLabel(null, {}), 'Choose a model')
  assert.equal(modelLabel({ providerId: 'local', model: 'qwen' }, {}), 'qwen')
  assert.equal(modelLabel({ providerId: 'openai', model: 'gpt-4o' }, { openai: 'OpenAI' }), 'gpt-4o · OpenAI')
  assert.equal(refAvailable({ providerId: 'openai', model: 'gpt-4o' }, sample), true)
  assert.equal(refAvailable({ providerId: 'openai', model: 'nope' }, sample), false)
  assert.equal(refAvailable(null, sample), false)
})
