import test from 'node:test'
import assert from 'node:assert/strict'
import { buildPreviewHtml, collectProjectFiles, defaultEntry } from './projectFiles'
import { parseMessageParts } from './messageParts'

test('file names come from the fence line, a first-line comment or the line above', () => {
  const reply = [
    '```html index.html',
    '<h1>Hi</h1>',
    '```',
    '**style.css**',
    '```css',
    'h1 { color: red }',
    '```',
    '```js',
    '// File: app.js',
    'console.log(1)',
    '```',
    '```python title="main.py"',
    'print(1)',
    '```',
  ].join('\n')
  const names = parseMessageParts(reply).flatMap((p) => (p.type === 'code' ? [p.filename] : []))
  assert.deepEqual(names, ['index.html', 'style.css', 'app.js', 'main.py'])
})

test('ordinary sentences are not mistaken for file names', () => {
  const parts = parseMessageParts('Here is the code in Python.\n```python\nprint(1)\n```')
  const code = parts.find((p) => p.type === 'code')
  assert.ok(code && code.type === 'code' && code.filename === undefined)
})

test('a single anonymous block is a snippet, several blocks are a project', () => {
  assert.equal(collectProjectFiles('```python\nprint(1)\n```').length, 0)
  const files = collectProjectFiles('```html\n<p>x</p>\n```\n```css\np{}\n```')
  assert.deepEqual(files.map((f) => f.path), ['index.html', 'style.css'])
  assert.equal(collectProjectFiles('```python app.py\nprint(1)\n```').length, 1)
})

test('the entry point is chosen sensibly', () => {
  assert.equal(defaultEntry(collectProjectFiles('```html\n<p>x</p>\n```\n```python\nprint(1)\n```')), 'index.html')
  assert.equal(defaultEntry([{ path: 'util.txt', content: 'x', language: 'text' }]), null)
})

test('the preview inlines local css and js', () => {
  const html = buildPreviewHtml([
    { path: 'index.html', language: 'html', content: '<html><head><link rel="stylesheet" href="style.css"></head><body><script src="script.js"></script></body></html>' },
    { path: 'style.css', language: 'css', content: 'body{color:red}' },
    { path: 'script.js', language: 'js', content: 'console.log("hi")' },
  ])
  assert.ok(html)
  assert.ok(html.includes('<style>\nbody{color:red}\n</style>'))
  assert.ok(html.includes('console.log("hi")'))
  assert.ok(!html.includes('href="style.css"'))
  assert.equal(buildPreviewHtml([{ path: 'a.py', content: 'x', language: 'python' }]), null)
})
