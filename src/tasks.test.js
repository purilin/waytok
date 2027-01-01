import { test } from 'node:test'
import assert from 'node:assert/strict'
import { newTask, trigger, action, pixel } from './tasks.js'

test('task drafts use independent steps and IDs', () => {
  const a = newTask('wayland-0')
  const b = newTask('wayland-1')
  a.actions[0].dx = 40
  assert.notEqual(a.id, b.id)
  assert.deepEqual(b.actions, [action('mouse')])
  assert.equal(trigger('yolo').class, null)
  assert.equal(b.count, 1)
})

test('scaled screenshot coordinates include the last pixel', () => {
  const currentTarget = { getBoundingClientRect: () => ({ left: 25, top: 5, width: 500, height: 300 }) }
  const frame = { width: 2000, height: 1200 }
  const locate = (clientX,clientY) => pixel({currentTarget,clientX,clientY},frame)
  assert.deepEqual(locate(275,155),{x:1000,y:600})
  assert.deepEqual(locate(525,305),{x:1999,y:1199})
  assert.deepEqual(locate(24,4),{x:0,y:0})
})
