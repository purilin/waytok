import { test } from 'node:test'
import assert from 'node:assert/strict'
import {
  fitsStepDepth,
  saveBlocks,
  loadBlocks,
  triggers,
  templateModes,
  actions,
  TASK_PRESETS,
  newTask,
  createTaskFromPreset,
  trigger,
  action,
  cloneStep,
  normalizeStep,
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
  saveThemeState,
  applyTheme,
} from './theme.js'

const HEX_RE = /^#[0-9a-f]{6}$/

test('task drafts use independent steps, unified trigger model, and unique IDs', () => {
  const a = newTask('wayland-0')
  const b = newTask('wayland-1')
  assert.notEqual(a.id, b.id)
  assert.deepEqual(a.trigger, { kind: 'always' })
  assert.equal(a.actions.length, 1)
  assert.deepEqual(a.actions[0], action('mouse', { target: 'point' }))
  assert.equal(a.interval, 33)
  assert.equal(triggers.point, undefined)
  a.actions[0].x = 0
  assert.equal(b.actions[0].x, 400)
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
  assert.equal(normalized.actions[1].interval, 33)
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
  task.actions.push({ ...action('ifDetected'), trigger: trigger('point') }, loopBlock)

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
  assert.equal(summarizeTaskTrigger(newTask('wayland-0')), '顺序执行')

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
  assert.equal(state.dynamicFromWallpaper, false)
  assert.equal(state.wallpaperPath, '')
  assert.deepEqual(state.wallpaperPalette, [])
  assert.equal(state.wallpaperSource, '')

  const applied = applyTheme({ seed: '#5f52a3', mode: 'dark' })
  assert.equal(applied.dark, true)
  assert.equal(applied.seed, '#5f52a3')
  assert.match(applied.scheme.primary, HEX_RE)
})

test('mouse action defaults, normalization, hold clamping, and offset filtering', () => {
  const hitMouse = action('mouse')
  assert.deepEqual(hitMouse, {
    kind: 'mouse',
    button: 'left',
    target: 'hit',
    dx: 0,
    dy: 0,
    hold: 0,
  })

  const currentMouse = action('mouse', { target: 'current', button: 'move', hold: 35.6 })
  assert.equal(currentMouse.target, 'current')
  assert.equal(currentMouse.button, 'left')
  assert.equal(currentMouse.hold, 36)

  // Legacy mouse step without target/hold normalizes cleanly with target='hit'
  const normLegacy = normalizeStep({ kind: 'mouse', dx: 15 })
  assert.equal(normLegacy.target, 'hit')
  assert.equal(normLegacy.button, 'left')
  assert.equal(normLegacy.dx, 15)
  assert.equal(normLegacy.dy, 0)
  assert.equal(normLegacy.hold, 0)

  // Preserves 'current', fixes 'move', clamps hold into [0, 10000]
  const normCurrent = normalizeStep({
    kind: 'mouse',
    target: 'current',
    button: 'move',
    dx: Number.NaN,
    dy: -12,
    hold: 25000,
  })
  assert.equal(normCurrent.target, 'current')
  assert.equal(normCurrent.button, 'left')
  assert.equal(normCurrent.dx, 0)
  assert.equal(normCurrent.dy, -12)
  assert.equal(normCurrent.hold, 10000)

  const normNegHold = normalizeStep({ kind: 'mouse', target: 'hit', hold: -50 })
  assert.equal(normNegHold.hold, 0)

  // collectMouseOffsets skips in-place ('current') clicks while keeping 1-based step indices
  const offsets = collectMouseOffsets([
    action('mouse', { target: 'current', dx: 99, dy: 99 }),
    action('wait'),
    action('mouse', { target: 'hit', dx: 12, dy: -4 }),
    { kind: 'mouse', button: 'right', dx: 5, dy: 6 },
  ])
  assert.deepEqual(offsets, [
    { step: 3, dx: 12, dy: -4 },
    { step: 4, dx: 5, dy: 6 },
  ])
})

test('createTaskFromPreset builds game-click, detect-click, loop-click, and blank tasks', () => {
  assert.deepEqual(
    TASK_PRESETS.map((p) => p.id),
    ['blank', 'game-click', 'detect-click', 'loop-click'],
  )

  const game = createTaskFromPreset('game-click', 'wayland-0')
  assert.equal(game.display, 'wayland-0')
  assert.deepEqual(game.trigger, { kind: 'always' })
  assert.equal(game.count, 0)
  assert.equal(game.interval, 33)
  assert.equal(game.actions.length, 3)
  assert.equal(game.actions[0].kind, 'mouse')
  assert.equal(game.actions[0].target, 'current')
  assert.equal(game.actions[0].hold, 30)
  assert.equal(game.actions[1].kind, 'waitUntil')
  assert.equal(game.actions[1].trigger.kind, 'template')
  assert.equal(game.actions[1].then[0].kind, 'mouse')
  assert.equal(game.actions[1].then[0].target, 'current')
  assert.equal(game.actions[1].then[0].hold, 30)
  assert.equal(game.actions[2].kind, 'wait')
  assert.equal(game.actions[2].ms, 500)

  const detect = createTaskFromPreset('detect-click', 'wayland-1')
  assert.equal(detect.count, 0)
  assert.equal(detect.interval, 33)
  assert.equal(detect.actions[0].kind, 'ifDetected')
  assert.equal(detect.actions[0].edge, true)
  assert.equal(detect.actions[0].then[0].target, 'hit')

  const loop = createTaskFromPreset('loop-click', 'wayland-2')
  assert.equal(loop.count, 0)
  assert.equal(loop.interval, 500)
  assert.equal(loop.actions[0].target, 'current')
  assert.equal(loop.actions[0].hold, 25)
  assert.equal(loop.actions[1].ms, 300)

  const blank = createTaskFromPreset('blank', 'wayland-0')
  assert.equal(blank.actions[0].target, 'point')
})

test('schemeToCssVars exports expressive tokens and theme persistence round-trips wallpaper fields', () => {
  for (const dark of [false, true]) {
    const scheme = generateScheme('#5f52a3', dark)
    const vars = schemeToCssVars(scheme, dark)
    assert.ok(vars['--md-hero-glow'].includes('radial-gradient'))
    assert.ok(vars['--md-accent-soft'].includes(scheme.primary))
    assert.ok(vars['--md-surface-glass'].includes('color-mix'))
    assert.ok(vars['--md-specular-rim'])
    assert.ok(vars['--surface-wash'].includes(scheme.primary))
    assert.ok(vars['--surface-hover'])
    assert.ok(vars['--hairline'])
    assert.ok(vars['--hairline-strong'])
  }

  // Round-trip extended state with mocked localStorage (including legacy partial payload)
  const store = new Map()
  const prevStorage = globalThis.localStorage
  globalThis.localStorage = {
    getItem: (k) => (store.has(k) ? store.get(k) : null),
    setItem: (k, v) => store.set(k, String(v)),
    removeItem: (k) => store.delete(k),
  }
  try {
    // Legacy v1 state without wallpaper fields loads with safe defaults
    store.set('waytok.theme.v1', JSON.stringify({ seed: '#5f52a3', mode: 'dark', dynamicFromPreview: true }))
    const legacyLoaded = loadThemeState()
    assert.deepEqual(legacyLoaded, {
      seed: '#5f52a3',
      mode: 'dark',
      dynamicFromPreview: true,
      dynamicFromWallpaper: false,
      wallpaperPath: '',
      wallpaperPalette: [],
      wallpaperSource: '',
    })

    // Save & reload full wallpaper state
    saveThemeState({
      seed: '#1a6585',
      mode: 'light',
      dynamicFromPreview: false,
      dynamicFromWallpaper: true,
      wallpaperPath: '/home/user/Pictures/sky.jpg',
      wallpaperPalette: ['#1a6585', '#5f52a3', 'invalid', '#1A6585', '#9c4328'],
      wallpaperSource: 'swww',
    })
    const loaded = loadThemeState()
    assert.deepEqual(loaded, {
      seed: '#1a6585',
      mode: 'light',
      dynamicFromPreview: false,
      dynamicFromWallpaper: true,
      wallpaperPath: '/home/user/Pictures/sky.jpg',
      wallpaperPalette: ['#1a6585', '#5f52a3', '#9c4328'],
      wallpaperSource: 'swww',
    })
  } finally {
    if (prevStorage === undefined) delete globalThis.localStorage
    else globalThis.localStorage = prevStorage
  }
})

test('named blocks persist nested steps and insert independent copies within depth limits', () => {
  const values = new Map()
  const storage = { getItem: key => values.get(key), setItem: (key, value) => values.set(key, value) }
  const wait = action('waitUntil')
  wait.onTimeout.push({ ...action('restart'), name: '重试' })
  assert.equal(wait.interval, 33)
  const steps = [{ ...action('repeat'), steps: [wait] }]
  saveBlocks([{ name: '重试流程', steps }], storage)
  wait.onTimeout.length = 0
  const [block] = loadBlocks(storage)
  assert.equal(block.name, '重试流程')
  assert.equal(fitsStepDepth(block.steps, 5), true)
  assert.equal(fitsStepDepth(block.steps, 6), false)
  const inserted = cloneStep(block.steps)
  inserted[0].steps[0].onTimeout[0].name = '改名'
  assert.deepEqual(block.steps[0].steps[0].onTimeout, [{ kind: 'restart', name: '重试' }])
})

test('absolute mouse positions preserve zero and do not contribute hit offsets', () => {
  const step = normalizeStep({ kind: 'mouse', target: 'point', x: 0, y: 25, name: '起点', button: 'move' })
  assert.equal(step.x, 0)
  assert.equal(step.y, 25)
  assert.equal(step.name, '起点')
  assert.equal(step.button, 'move')
  assert.deepEqual(collectMouseOffsets([step]), [])
})
