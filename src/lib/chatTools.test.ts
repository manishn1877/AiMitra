import test from 'node:test'
import assert from 'node:assert/strict'
import {
  buildPrompt,
  conversationToMarkdown,
  filterConversations,
  ramFit,
  safeFileName,
} from './chatTools'
import type { Conversation } from './chatStore'

const conversation: Conversation = {
  id: '1',
  title: 'Sort a list',
  createdAt: 0,
  updatedAt: 0,
  messages: [
    { id: 'a', role: 'user', content: 'How do I sort in Python?', timestamp: 0 },
    { id: 'b', role: 'assistant', content: 'Use `sorted(x)`.', timestamp: 0 },
  ],
}

test('the question comes before attached files', () => {
  const prompt = buildPrompt('Fix this', [
    { name: 'a.py', content: 'print(1)', truncated: false, sizeBytes: 8 },
  ])
  assert.ok(prompt.startsWith('Fix this'))
  assert.ok(prompt.includes('Attached file `a.py`:\n```\nprint(1)\n```'))
})

test('the fence grows when the file itself contains fences', () => {
  const prompt = buildPrompt('Explain', [
    { name: 'r.md', content: '```js\nx\n```', truncated: true, sizeBytes: 11 },
  ])
  assert.ok(prompt.includes('````\n```js'))
  assert.ok(prompt.includes('(shortened)'))
})

test('chats are found by title or by message text', () => {
  assert.equal(filterConversations([conversation], 'sort').length, 1)
  assert.equal(filterConversations([conversation], 'SORTED').length, 1)
  assert.equal(filterConversations([conversation], 'rust').length, 0)
  assert.equal(filterConversations([conversation], '  ').length, 1)
})

test('a chat exports as markdown', () => {
  const md = conversationToMarkdown(conversation)
  assert.ok(md.startsWith('# Sort a list'))
  assert.ok(md.includes('## You\n\nHow do I sort in Python?'))
  assert.ok(md.includes('## AiMitra\n\nUse `sorted(x)`.'))
})

test('export file names are safe', () => {
  assert.equal(safeFileName('Fix: C:\\temp\\a?.py'), 'fix-c-temp-a-py.md')
  assert.equal(safeFileName('???'), 'chat.md')
})

test('RAM fit labels', () => {
  assert.equal(ramFit(8, 3), 'good')
  assert.equal(ramFit(4, 3), 'tight')
  assert.equal(ramFit(2, 3), 'too-big')
  assert.equal(ramFit(0, 3), 'unknown')
})

import { formatRunOutput, needsKeyboard } from './chatTools'

test('run output is formatted for the chat', () => {
  const ok = formatRunOutput('python', { stdout: '4\n', stderr: '', exit_code: 0, timed_out: false })
  assert.equal(ok, '**Output** (python, exit code 0)\n```text\n4\n```')
  const bad = formatRunOutput('javascript', { stdout: '', stderr: 'boom', exit_code: 1, timed_out: false })
  assert.ok(bad.includes('exit code 1') && bad.includes('boom'))
  assert.ok(formatRunOutput('python', { stdout: '', stderr: '', exit_code: 0, timed_out: false }).includes('(no output)'))
  assert.ok(formatRunOutput('python', { stdout: '', stderr: '', exit_code: null, timed_out: true }).includes('time limit'))
})

test('programs that wait for typing are detected', () => {
  assert.equal(needsKeyboard('python', 'x = int(input("a: "))'), true)
  assert.equal(needsKeyboard('python', 'print("hi")'), false)
  assert.equal(needsKeyboard('python', 'reinput(3)'), false)
  assert.equal(needsKeyboard('javascript', "const rl = require('readline')"), true)
  assert.equal(needsKeyboard('javascript', 'console.log(1)'), false)
})

import { referencesFooter, withProjectContext } from './chatTools'

test('project context goes after the question', () => {
  const text = withProjectContext('Where is login?', '### a.ts:1-5\ncode')
  assert.ok(text.startsWith('Where is login?'))
  assert.ok(text.includes('### a.ts:1-5'))
  assert.equal(withProjectContext('Hi', null), 'Hi')
  assert.equal(withProjectContext('Hi', '  '), 'Hi')
})

test('searched files are listed as evidence', () => {
  assert.equal(referencesFooter([]), '')
  assert.equal(referencesFooter(['a.ts:1-40', 'b.py:3-9']), '\n\n**Searched project files:** `a.ts:1-40`, `b.py:3-9`')
})
