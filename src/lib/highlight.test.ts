import test from 'node:test'
import assert from 'node:assert/strict'
import { highlight, languageFamily } from './highlight'

const join = (t: { text: string }[]) => t.map((x) => x.text).join('')

test('tokens always reassemble to the original code', () => {
  const code = 'def f(x):\n    # hi\n    return "a\\"b" + 12.5  # end\n'
  assert.equal(join(highlight(code, 'python')), code)
  const js = 'const a = `t${1}`; /* c */ let b = \'x\' // y'
  assert.equal(join(highlight(js, 'ts')), js)
})

test('keywords, strings, numbers and comments are classified', () => {
  const t = highlight('return "s" 42 // c', 'js')
  const kinds = t.filter((x) => x.kind !== 'plain').map((x) => x.kind)
  assert.deepEqual(kinds, ['keyword', 'string', 'number', 'comment'])
})

test('keywords inside strings and comments are not keywords', () => {
  const t = highlight('# return if\nx = "for"', 'py')
  assert.ok(!t.some((x) => x.kind === 'keyword'))
})

test('unknown language stays plain', () => {
  assert.deepEqual(highlight('whatever', 'brainfuck'), [{ kind: 'plain', text: 'whatever' }])
  assert.equal(languageFamily('Python'), 'py')
})

test('sql keywords are case-insensitive', () => {
  assert.equal(highlight('SELECT * FROM t', 'sql')[0].kind, 'keyword')
})
