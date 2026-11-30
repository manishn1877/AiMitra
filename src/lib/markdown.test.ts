import test from 'node:test'
import assert from 'node:assert/strict'
import { parseInline, parseMarkdown } from './markdown'

test('plain text is untouched', () => {
  assert.deepEqual(parseInline('hello world'), [{ type: 'text', text: 'hello world' }])
})

test('inline code, bold and italic', () => {
  const r = parseInline('use `x` and **bold** and *it*')
  assert.deepEqual(r.map((n) => n.type), ['text', 'code', 'text', 'strong', 'text', 'em'])
})

test('snake_case and math stars are not italicised', () => {
  assert.deepEqual(parseInline('my_var_name'), [{ type: 'text', text: 'my_var_name' }])
  assert.deepEqual(parseInline('2 * 3 * 4'), [{ type: 'text', text: '2 * 3 * 4' }])
})

test('only http(s) links become links', () => {
  assert.equal(parseInline('[a](https://x.dev/p)')[0].type, 'link')
  const bad = parseInline('[a](javascript:alert(1))')
  assert.ok(bad.every((n) => n.type !== 'link'))
})

test('html is kept as text, never interpreted', () => {
  const r = parseInline('<img src=x onerror=alert(1)>')
  assert.deepEqual(r, [{ type: 'text', text: '<img src=x onerror=alert(1)>' }])
})

test('headings, lists, quotes and rules', () => {
  const b = parseMarkdown('# Title\n\nintro\nline\n\n- a\n- b\n\n1. one\n2. two\n\n> note\n\n---')
  assert.deepEqual(b.map((x) => x.type), ['heading', 'paragraph', 'list', 'list', 'quote', 'rule'])
  const bullets = b[2]
  assert.ok(bullets.type === 'list' && !bullets.ordered && bullets.items.length === 2)
  const nums = b[3]
  assert.ok(nums.type === 'list' && nums.ordered)
})

test('unterminated markers fall back to text', () => {
  assert.deepEqual(parseInline('a **b'), [{ type: 'text', text: 'a **b' }])
  assert.deepEqual(parseInline('a `b'), [{ type: 'text', text: 'a `b' }])
})
