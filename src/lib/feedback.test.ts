import { test } from 'node:test'
import assert from 'node:assert/strict'
import { buildIssueUrl, countRatings } from './feedback'
import { formatElapsed } from './elapsed'
import { speechText, voiceErrorMessage, isKnownVoiceLanguage, VOICE_UNSUPPORTED_MESSAGE } from './voice'

test('formatElapsed', () => {
  assert.equal(formatElapsed(0), '0:00')
  assert.equal(formatElapsed(7400), '0:07')
  assert.equal(formatElapsed(65000), '1:05')
  assert.equal(formatElapsed(-5), '0:00')
  assert.equal(formatElapsed(NaN), '0:00')
})

test('issue url never includes chat text unless provided', () => {
  const url = new URL(buildIssueUrl({ kind: 'bad-reply', note: 'wrong answer', appVersion: '0.3.0', model: 'qwen' }))
  assert.equal(url.hostname, 'github.com')
  assert.equal(url.pathname, '/manishn1877/AiMitra/issues/new')
  const body = url.searchParams.get('body') ?? ''
  assert.ok(body.includes('wrong answer'))
  assert.ok(!body.includes('## The reply'))
  assert.ok(!body.includes('## My question'))
  assert.equal(url.searchParams.get('labels'), 'feedback,model-quality')
})

test('issue url includes reply only when given, and is shortened', () => {
  const reply = 'x'.repeat(5000)
  const raw = buildIssueUrl({ kind: 'bad-reply', note: 'n', appVersion: '1', reply })
  const body = new URL(raw).searchParams.get('body') ?? ''
  assert.ok(body.includes('## The reply'))
  assert.ok(body.includes('(shortened)'))
  assert.ok(raw.length < 6000)
})

test('countRatings', () => {
  assert.deepEqual(countRatings({ a: 'up', b: 'down', c: 'up' }), { up: 2, down: 1 })
  assert.deepEqual(countRatings({}), { up: 0, down: 0 })
})

test('speechText drops code and markup', () => {
  const t = speechText('# Title\nUse **bold** and `x`.\n```js\nconsole.log(1)\n```\nSee [docs](http://a.b).')
  assert.ok(!t.includes('console.log'))
  assert.ok(!t.includes('http'))
  assert.ok(t.includes('Title'))
  assert.ok(t.includes('bold'))
  assert.ok(t.includes('code omitted'))
})

test('voiceErrorMessage is helpful', () => {
  assert.ok(voiceErrorMessage('not-allowed').includes('Microphone'))
  assert.ok(voiceErrorMessage(undefined).includes('type'))
})

test('voice languages and fallback hint', () => {
  assert.ok(isKnownVoiceLanguage('hi-IN'))
  assert.ok(!isKnownVoiceLanguage('xx-XX'))
  assert.ok(VOICE_UNSUPPORTED_MESSAGE.includes('Win + H'))
})
