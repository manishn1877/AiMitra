// Guards against the most common wiring bug: the UI calling a backend command that is not
// registered (or was renamed). Reads the source files, so it needs no running app.
import test from 'node:test'
import assert from 'node:assert/strict'
import { readFileSync, readdirSync, statSync } from 'node:fs'
import { join } from 'node:path'

function walk(dir: string, out: string[] = []): string[] {
  for (const name of readdirSync(dir)) {
    const full = join(dir, name)
    if (statSync(full).isDirectory()) walk(full, out)
    else if (/\.(ts|tsx)$/.test(name) && !name.endsWith('.test.ts')) out.push(full)
  }
  return out
}

function registeredCommands(): Set<string> {
  const main = readFileSync(join('src-tauri', 'src', 'main.rs'), 'utf8')
  const start = main.indexOf('generate_handler![')
  assert.ok(start > 0, 'generate_handler! not found in main.rs')
  const end = main.indexOf(']', start)
  const names = main
    .slice(start + 'generate_handler!['.length, end)
    .split('\n')
    .map((l) => l.replace(/\/\/.*$/, '').trim().replace(/,$/, ''))
    .filter(Boolean)
    .map((p) => p.split('::').pop() as string)
  return new Set(names)
}

test('every command the UI invokes is registered in the backend', () => {
  const registered = registeredCommands()
  const missing: string[] = []
  let found = 0
  for (const file of walk('src')) {
    const text = readFileSync(file, 'utf8')
    for (const m of text.matchAll(/invoke(?:<[^>(]*(?:\([^)]*\)[^>(]*)*>)?\(\s*'([a-z_0-9]+)'/g)) {
      found += 1
      if (!registered.has(m[1])) missing.push(`${file}: ${m[1]}`)
    }
  }
  assert.ok(found > 20, `only found ${found} invoke calls; the pattern may be out of date`)
  assert.deepEqual(missing, [])
})

test('the registered command list is not empty and has no duplicates', () => {
  const main = readFileSync(join('src-tauri', 'src', 'main.rs'), 'utf8')
  const start = main.indexOf('generate_handler![')
  const block = main.slice(start, main.indexOf(']', start))
  const names = block
    .split('\n')
    .slice(1)
    .map((l) => l.replace(/\/\/.*$/, '').trim().replace(/,$/, ''))
    .filter(Boolean)
  assert.ok(names.length > 30)
  assert.equal(new Set(names).size, names.length)
})
