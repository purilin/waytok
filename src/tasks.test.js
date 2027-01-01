import { test } from 'node:test'
import assert from 'node:assert/strict'
import {
  triggers,
  templateModes,
  actions,
  newTask,
  trigger,
  action,
  cloneStep,
  normalizeTask,
  migrateTopTriggerToBlock,
  hasStepKind,
  collectTriggers,
  collectMouseOffsets,
  summarizeTaskTrigger,
  pixel,
  cropEdge,
  cropBox,
  clampRegion,
} from './tasks.js'
import {
  PRESET_SEEDS,
  DEFAULT_SEED,
  generateScheme,
  schemeToCssVars,
  contrastRatio,
  extractSeedFromPalette,
  loadThemeState,
  applyTheme,
} from './theme.js'

const HEX_RE = /^#[0-9a-f]{6}$/

test('task drafts use independent steps, unified trigger model, and unique IDs', () => {
  const a = newTask('wayland-0')
  const b = newTask('wayland-1')
  assert.notEqual(a.id, b.id)
  assert.deepEqual(a.trigger, { kind: 'always' })
  assert.equal(a.actions.length, 1)
  assert.equal(a.actions[0].kind, 'ifDetected')
  assert.equal(a.actions[0].trigger.kind, 'point')
  assert.deepEqual(a.actions[0].then, [action('mouse')])
  assert.deepEqual(a.actions[0].otherwise, [])

  a.actions[0].then[0].dx = 40
  assert.equal(b.actions[0].then[0].dx, 0)
  assert.equal(trigger('yolo').class, null)
  assert.equal(trigger('yolo').region, null)
  assert.equal(trigger('template').threshold, 85)
  assert.equal(trigger('template').mode, 'auto')
  assert.equal(trigger('template').region, null)
  assert.equal(trigger('color').region, null)
  assert.equal(b.count, 1)
  assert.equal(triggers.template, '图片模板')
  assert.equal(templateModes.auto, '智能多尺度')
  assert.equal(actions.waitUntil, '等待触发块')
})

test('scaled screenshot coordinates include the last pixel', () => {
  const currentTarget = { getBoundingClientRect: () => ({ left: 25, top: 5, width: 500, height: 300 }) }
  const frame = { width: 2000, height: 1200 }
  const locate = (clientX, clientY) => pixel({ currentTarget, clientX, clientY }, frame)
  assert.deepEqual(locate(275, 155), { x: 1000, y: 600 })
  assert.deepEqual(locate(525, 305), { x: 1999, y: 1199 })
  assert.deepEqual(locate(24, 4), { x: 0, y: 0 })
})

test('template crops use native frame dimensions for both drag directions', () => {
  const currentTarget = { getBoundingClientRect: () => ({ left: 25, top: 5, width: 500, height: 300 }) }
  const frame = { width: 1250, height: 750 }
  const edge = (clientX, clientY) => cropEdge({ currentTarget, clientX, clientY }, frame)
  assert.deepEqual(cropBox(edge(525, 305), edge(25, 5)), { x: 0, y: 0, ...frame })
  assert.deepEqual(cropBox(edge(125, 155), edge(600, -10)), { x: 250, y: 0, width: 1000, height: 375 })
  assert.deepEqual(cropBox(edge(25.4, 5.4), edge(25, 5)), { x: 0, y: 0, width: 1, height: 1 })
  assert.equal(cropBox(edge(25, 5), edge(25, 305)), null)
  assert.equal(cropBox(edge(25, 5), edge(525, 5)), null)
})

test('clampRegion clips boxes cleanly to frame bounds and rejects empty regions', () => {
  const frame = { width: 1920, height: 1080 }
  assert.deepEqual(clampRegion({ x: -20, y: 10, width: 100, height: 50 }, frame), {
    x: 0,
    y: 10,
    width: 80,
    height: 50,
  })
  assert.deepEqual(clampRegion({ x: 1850, y: 1050, width: 200, height: 100 }, frame), {
    x: 1850,
    y: 1050,
    width: 70,
    height: 30,
  })
  assert.equal(clampRegion({ x: 2000, y: 100, width: 50, height: 50 }, frame), null)
  assert.equal(clampRegion({ x: 10, y: 10, width: 0, height: 50 }, frame), null)
  assert.equal(clampRegion(null, frame), null)
})

test('normalizeTask upgrades legacy triggers and block actions while preserving extra fields', () => {
  const legacy = {
    id: 'legacy-1',
    name: '旧任务',
    display: 'wayland-0',
    customMeta: 'keep-me',
    trigger: { kind: 'template', path: '/tmp/a.png', tolerance: 15, extraTag: 42 },
    actions: [
      { kind: 'ifDetected', trigger: { kind: 'color', hex: '#ff0000' }, then: [{ kind: 'mouse', dx: 5 }] },
      { kind: 'waitUntil', trigger: { kind: 'yolo', path: '/tmp/m.onnx' }, on_timeout: [{ kind: 'key', chord: 'Escape' }] },
      { kind: 'repeat' },
    ],
    interval: 500,
    delay: 1000,
    count: 2,
    edge: true,
  }

  const normalized = normalizeTask(legacy)
  assert.equal(normalized.customMeta, 'keep-me')
  assert.equal(normalized.trigger.threshold, 85)
  assert.equal(normalized.trigger.mode, 'auto')
  assert.equal(normalized.trigger.region, null)
  assert.equal(normalized.trigger.extraTag, 42)
  assert.deepEqual(normalized.actions[0].otherwise, [])
  assert.equal(normalized.actions[0].trigger.region, null)
  assert.equal(normalized.actions[0].then[0].button, 'left')
  assert.equal(normalized.actions[0].then[0].dy, 0)
  assert.deepEqual(normalized.actions[1].then, [])
  assert.deepEqual(normalized.actions[1].onTimeout, [{ kind: 'key', chord: 'Escape' }])
  assert.equal(normalized.actions[1].on_timeout, undefined)
  assert.equal(normalized.actions[1].timeout, 10000)
  assert.equal(normalized.actions[1].interval, 250)
  assert.equal(normalized.actions[1].trigger.region, null)
  assert.deepEqual(normalized.actions[2].steps, [])
  assert.equal(normalized.actions[2].times, 3)

  // Original object must not be mutated
  assert.equal(legacy.trigger.threshold, undefined)
})

test('migrateTopTriggerToBlock wraps legacy root trigger into an ifDetected step', () => {
  const legacy = {
    id: 'mig-1',
    name: '迁移任务',
    display: 'wayland-0',
    trigger: trigger('color'),
    actions: [action('mouse'), action('wait')],
    interval: 1000,
    delay: 3000,
    count: 1,
    edge: true,
  }
  const migrated = migrateTopTriggerToBlock(legacy)
  assert.equal(migrated, legacy)
  assert.deepEqual(migrated.trigger, { kind: 'always' })
  assert.equal(migrated.edge, false)
  assert.equal(migrated.actions.length, 1)
  assert.equal(migrated.actions[0].kind, 'ifDetected')
  assert.equal(migrated.actions[0].trigger.kind, 'color')
  assert.equal(migrated.actions[0].edge, true)
  assert.equal(migrated.actions[0].then.length, 2)
  assert.deepEqual(migrated.actions[0].otherwise, [])

  // Idempotent when already unified
  migrateTopTriggerToBlock(migrated)
  assert.equal(migrated.actions.length, 1)
})

test('hasStepKind, collectTriggers, summarizeTaskTrigger, and cloneStep work recursively', () => {
  const task = newTask('wayland-0', '复合流程')
  const waitBlock = action('waitUntil')
  waitBlock.then = [
    { kind: 'mouse', button: 'left', dx: 12, dy: -8 },
    { kind: 'command', script: 'echo hi' },
  ]
  const loopBlock = action('repeat')
  loopBlock.steps = [waitBlock]
  task.actions.push(loopBlock)

  assert.equal(hasStepKind(task.actions, 'command'), true)
  assert.equal(hasStepKind(task.actions, ['key', 'text']), false)
  assert.equal(hasStepKind(task.actions, ['key', 'mouse']), true)

  const found = collectTriggers(task)
  assert.equal(found.length, 2)
  assert.equal(found[0].trigger.kind, 'point')
  assert.deepEqual(found[0].mouseOffsets, [{ step: 1, dx: 0, dy: 0 }])
  assert.equal(found[1].trigger.kind, 'template')
  assert.deepEqual(found[1].mouseOffsets, [{ step: 1, dx: 12, dy: -8 }])
  assert.deepEqual(collectMouseOffsets(waitBlock.then), [{ step: 1, dx: 12, dy: -8 }])

  assert.equal(summarizeTaskTrigger(task), '2 个条件块')
  assert.equal(summarizeTaskTrigger(newTask('wayland-0')), '固定位置')

  const cloned = cloneStep(loopBlock)
  cloned.steps[0].timeout = 5000
  assert.equal(loopBlock.steps[0].timeout, 10000)
})

test('generateScheme produces valid MD3 hex tokens with WCAG AA+ contrast in light and dark modes', () => {
  const expectedKeys = [
    'primary', 'onPrimary', 'primaryContainer', 'onPrimaryContainer',
    'secondary', 'onSecondary', 'secondaryContainer', 'onSecondaryContainer',
    'tertiary', 'onTertiary', 'tertiaryContainer', 'onTertiaryContainer',
    'surface', 'surfaceDim', 'surfaceContainerLowest', 'surfaceContainerLow',
    'surfaceContainer', 'surfaceContainerHigh', 'surfaceContainerHighest',
    'onSurface', 'onSurfaceVariant', 'outline', 'outlineVariant',
    'error', 'onError', 'errorContainer', 'onErrorContainer',
    'inverseSurface', 'inverseOnSurface', 'inversePrimary', 'scrim',
  ]

  const seeds = [...PRESET_SEEDS.map((s) => s.hex), '#ffff00', '#0000ff', '#000000', '#ffffff', '#ff00ff']
  for (const seed of seeds) {
    for (const dark of [false, true]) {
      const scheme = generateScheme(seed, dark)
      for (const key of expectedKeys) {
        assert.match(scheme[key], HEX_RE, `${seed} (${dark ? 'dark' : 'light'}) ${key}=${scheme[key]}`)
      }
      assert.ok(contrastRatio(scheme.onPrimary, scheme.primary) >= 4.5, `onPrimary contrast for ${seed} dark=${dark}`)
      assert.ok(contrastRatio(scheme.onPrimaryContainer, scheme.primaryContainer) >= 4.5, `onPrimaryContainer contrast for ${seed} dark=${dark}`)
      assert.ok(contrastRatio(scheme.onSecondary, scheme.secondary) >= 4.5, `onSecondary contrast for ${seed} dark=${dark}`)
      assert.ok(contrastRatio(scheme.onTertiary, scheme.tertiary) >= 4.5, `onTertiary contrast for ${seed} dark=${dark}`)
      assert.ok(contrastRatio(scheme.onError, scheme.error) >= 4.5, `onError contrast for ${seed} dark=${dark}`)
      assert.ok(contrastRatio(scheme.onSurface, scheme.surface) >= 7.0, `onSurface contrast for ${seed} dark=${dark}`)
      assert.ok(contrastRatio(scheme.onSurfaceVariant, scheme.surfaceContainerHighest) >= 4.5, `onSurfaceVariant contrast for ${seed} dark=${dark}`)
      assert.ok(contrastRatio(scheme.inverseOnSurface, scheme.inverseSurface) >= 7.0, `inverseOnSurface contrast for ${seed} dark=${dark}`)
    }
  }

  const vars = schemeToCssVars(generateScheme(DEFAULT_SEED, false), false)
  assert.match(vars['--md-primary'], HEX_RE)
  assert.equal(vars['--accent'], vars['--md-primary'])
  assert.equal(vars['--tonal'], vars['--md-primary-container'])
})

test('extractSeedFromPalette picks vibrant harmonious seeds and falls back on neutrals', () => {
  assert.equal(extractSeedFromPalette(['#121212', '#2684d4', '#f4f4f4']), '#2684d4')
  assert.equal(extractSeedFromPalette(['#222222', '#777777', '#eeeeee']), DEFAULT_SEED)
  assert.equal(extractSeedFromPalette([]), DEFAULT_SEED)
  assert.equal(extractSeedFromPalette(null), DEFAULT_SEED)
})

test('theme persistence and applyTheme are safe in Node environment', () => {
  const state = loadThemeState()
  assert.equal(state.seed, DEFAULT_SEED)
  assert.equal(state.mode, 'system')
  assert.equal(state.dynamicFromPreview, false)

  const applied = applyTheme({ seed: '#5f52a3', mode: 'dark' })
  assert.equal(applied.dark, true)
  assert.equal(applied.seed, '#5f52a3')
  assert.match(applied.scheme.primary, HEX_RE)
})
