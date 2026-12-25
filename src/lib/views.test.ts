import { test } from 'node:test'
import assert from 'node:assert/strict'
import { NAV_GROUPS, VIEW_LIST } from './views'

test('every view is reachable from exactly one sidebar item', () => {
  const grouped = NAV_GROUPS.flatMap((g) => g.views).sort()
  assert.deepEqual(grouped, VIEW_LIST.map((v) => v.id).sort())
})
