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

test('php, ruby, swift and kotlin have their own keywords', () => {
  const kind = (code: string, lang: string, word: string) => highlight(code, lang).find((x) => x.text.includes(word))?.kind
  assert.equal(kind('foreach ($a as $b) {}', 'php', 'foreach'), 'keyword')
  assert.equal(kind('# note\nputs 1', 'ruby', 'note'), 'comment')
  assert.equal(highlight('def hi\nend', 'rb')[0].kind, 'keyword')
  assert.equal(highlight('guard let x = y else { return }', 'swift')[0].kind, 'keyword')
  assert.equal(highlight('fun main() {}', 'kt')[0].kind, 'keyword')
  assert.equal(highlight('# c\necho 1', 'php')[0].kind, 'comment')
  assert.equal(languageFamily('kotlin'), 'kotlin')
})
