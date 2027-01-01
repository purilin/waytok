export const triggers = {
  color: '颜色',
  template: '图片模板',
  yolo: 'YOLO',
}

export function triggerLabel(kind) {
  return kind === 'point' ? '固定位置（旧版）' : triggers[kind] || kind
}

export const templateModes = {
  auto: '智能多尺度',
  fast: '快速 1:1',
  exact: '精确容差',
}

export const actions = {
  ifDetected: '条件触发块',
  waitUntil: '等待触发块',
  repeat: '循环步骤块',
  restart: '从头开始',
  mouse: '鼠标',
  key: '组合键',
  text: '输入文字',
  wait: '等待',
  command: '命令',
}

export function trigger(kind) {
  switch (kind) {
    case 'always':
      return { kind: 'always' }
    case 'point':
      return { kind: 'point', x: 400, y: 300 }
    case 'color':
      return { kind: 'color', hex: '#1c8063', tolerance: 10, region: null }
    case 'template':
      return { kind: 'template', path: '', tolerance: 12, threshold: 85, mode: 'auto', region: null }
    case 'yolo':
      return { kind: 'yolo', path: '', class: null, confidence: 60, size: 640, region: null }
    default:
      return { kind }
  }
}

export function action(kind, opts = {}) {
  switch (kind) {
    case 'mouse': {
      const target = ['current', 'point'].includes(opts?.target) ? opts.target : 'hit'
      const rawButton = opts?.button || 'left'
      const button = target === 'current' && rawButton === 'move' ? 'left' : rawButton
      const dx = Number.isFinite(opts?.dx) ? opts.dx : 0
      const dy = Number.isFinite(opts?.dy) ? opts.dy : 0
      const hold =
        Number.isFinite(opts?.hold) && opts.hold > 0
          ? Math.min(10000, Math.round(opts.hold))
          : 0
      const mouse = { kind: 'mouse', button, target, dx, dy, hold }
      if (target === 'point') {
        mouse.x = opts.x ?? 400
        mouse.y = opts.y ?? 300
      }
      return mouse
    }
    case 'key':
      return { kind: 'key', chord: 'Return' }
    case 'text':
      return { kind: 'text', text: '' }
    case 'wait':
      return { kind: 'wait', ms: 500 }
    case 'command':
      return { kind: 'command', script: '' }
    case 'ifDetected':
      return {
        kind: 'ifDetected',
        trigger: trigger('template'),
        edge: false,
        then: [action('mouse')],
        otherwise: [],
      }
    case 'waitUntil':
      return {
        kind: 'waitUntil',
        trigger: trigger('template'),
        timeout: 10000,
        interval: 33,
        then: [action('mouse')],
        onTimeout: [],
      }
    case 'repeat':
      return {
        kind: 'repeat',
        times: 3,
        steps: [action('wait')],
      }
    default:
      return { kind }
  }
}

export const TASK_PRESETS = [
  {
    id: 'blank',
    name: '固定位置点击',
    description: '点击屏幕上的指定坐标位置',
  },
  {
    id: 'game-click',
    name: '游戏原地触发点击',
    description: '不移动光标，适合 3D 游戏与锁视角场景',
  },
  {
    id: 'detect-click',
    name: '识别画面后点击',
    description: '检测到图片模板出现时自动点击命中位置',
  },
  {
    id: 'loop-click',
    name: '定时原地连点',
    description: '按固定节奏在当前光标位置连续点击',
  },
]

export function newTask(display, name = '新建任务') {
  return {
    id: crypto.randomUUID(),
    name,
    display,
    trigger: trigger('always'),
    actions: [action('mouse', { target: 'point' })],
    interval: 33,
    delay: 3000,
    count: 1,
    edge: false,
  }
}

export function createTaskFromPreset(presetId, display, name) {
  switch (presetId) {
    case 'game-click':
      return {
        id: crypto.randomUUID(),
        name: name || '游戏原地触发点击',
        display,
        trigger: trigger('always'),
        actions: [
          action('mouse', { button: 'left', target: 'current', hold: 30 }),
          {
            kind: 'waitUntil',
            trigger: trigger('template'),
            timeout: 10000,
            interval: 33,
            then: [action('mouse', { button: 'left', target: 'current', hold: 30 })],
            onTimeout: [],
          },
          action('wait'),
        ],
        interval: 33,
        delay: 3000,
        count: 0,
        edge: false,
      }
    case 'detect-click':
      return {
        id: crypto.randomUUID(),
        name: name || '识别画面后点击',
        display,
        trigger: trigger('always'),
        actions: [
          {
            kind: 'ifDetected',
            trigger: trigger('template'),
            edge: true,
            then: [action('mouse', { button: 'left', target: 'hit' })],
            otherwise: [],
          },
        ],
        interval: 33,
        delay: 3000,
        count: 0,
        edge: false,
      }
    case 'loop-click':
      return {
        id: crypto.randomUUID(),
        name: name || '定时原地连点',
        display,
        trigger: trigger('always'),
        actions: [
          action('mouse', { button: 'left', target: 'current', hold: 25 }),
          { kind: 'wait', ms: 300 },
        ],
        interval: 500,
        delay: 3000,
        count: 0,
        edge: false,
      }
    case 'blank':
    default:
      return newTask(display, name || '新建任务')
  }
}

function deepClone(value) {
  if (value === null || typeof value !== 'object') return value
  if (Array.isArray(value)) return value.map(deepClone)
  const out = {}
  for (const key of Object.keys(value)) {
    out[key] = deepClone(value[key])
  }
  return out
}

export function cloneStep(step) {
  return deepClone(step)
}

export function normalizeTrigger(raw) {
  if (!raw || typeof raw !== 'object') return trigger('always')
  const base = trigger(raw.kind)
  const cloned = deepClone(raw)
  const merged = { ...base, ...cloned }
  if (merged.kind === 'color' || merged.kind === 'template' || merged.kind === 'yolo') {
    if (merged.region === undefined) merged.region = null
  }
  if (merged.kind === 'template') {
    if (merged.threshold === undefined) merged.threshold = 85
    if (merged.mode === undefined) merged.mode = 'auto'
    if (merged.tolerance === undefined) merged.tolerance = 12
  }
  if (merged.kind === 'yolo') {
    if (merged.class === undefined) merged.class = null
    if (merged.confidence === undefined) merged.confidence = 60
    if (merged.size === undefined) merged.size = 640
  }
  return merged
}

export function normalizeStep(raw) {
  if (!raw || typeof raw !== 'object') return action('wait')
  const cloned = deepClone(raw)
  if (cloned.kind === 'ifDetected') {
    return {
      ...cloned,
      kind: 'ifDetected',
      trigger: normalizeTrigger(cloned.trigger || trigger('template')),
      edge: Boolean(cloned.edge),
      then: Array.isArray(cloned.then) ? cloned.then.map(normalizeStep) : [],
      otherwise: Array.isArray(cloned.otherwise) ? cloned.otherwise.map(normalizeStep) : [],
    }
  }
  if (cloned.kind === 'waitUntil') {
    const rawTimeoutSteps = Array.isArray(cloned.onTimeout)
      ? cloned.onTimeout
      : Array.isArray(cloned.on_timeout)
        ? cloned.on_timeout
        : []
    delete cloned.on_timeout
    return {
      ...cloned,
      kind: 'waitUntil',
      trigger: normalizeTrigger(cloned.trigger || trigger('template')),
      timeout: cloned.timeout ?? 10000,
      interval: cloned.interval ?? 33,
      then: Array.isArray(cloned.then) ? cloned.then.map(normalizeStep) : [],
      onTimeout: rawTimeoutSteps.map(normalizeStep),
    }
  }
  if (cloned.kind === 'repeat') {
    return {
      ...cloned,
      kind: 'repeat',
      times: cloned.times ?? 3,
      steps: Array.isArray(cloned.steps) ? cloned.steps.map(normalizeStep) : [],
    }
  }
  if (cloned.kind === 'mouse') {
    return { ...cloned, ...action('mouse', cloned) }
  }
  const defaults = action(cloned.kind)
  const merged = { ...defaults, ...cloned }
  return merged
}

export function normalizeTask(raw) {
  if (!raw || typeof raw !== 'object') return newTask('')
  const cloned = deepClone(raw)
  return {
    ...cloned,
    trigger: normalizeTrigger(cloned.trigger),
    actions: Array.isArray(cloned.actions) ? cloned.actions.map(normalizeStep) : [],
    interval: cloned.interval ?? 33,
    delay: cloned.delay ?? 3000,
    count: cloned.count ?? 1,
    edge: Boolean(cloned.edge),
  }
}

export function migrateTopTriggerToBlock(task) {
  if (!task?.trigger || task.trigger.kind === 'always') return task
  const block = {
    kind: 'ifDetected',
    trigger: task.trigger,
    edge: Boolean(task.edge),
    then: Array.isArray(task.actions) ? task.actions : [],
    otherwise: [],
  }
  task.trigger = trigger('always')
  task.edge = false
  task.actions = [block]
  return task
}

export function hasStepKind(steps, kinds) {
  if (!Array.isArray(steps) || !steps.length) return false
  const target = kinds instanceof Set ? kinds : new Set(Array.isArray(kinds) ? kinds : [kinds])
  for (const step of steps) {
    if (!step) continue
    if (target.has(step.kind)) return true
    if (step.kind === 'ifDetected') {
      if (hasStepKind(step.then, target) || hasStepKind(step.otherwise, target)) return true
    } else if (step.kind === 'waitUntil') {
      if (hasStepKind(step.then, target) || hasStepKind(step.onTimeout || step.on_timeout, target)) return true
    } else if (step.kind === 'repeat') {
      if (hasStepKind(step.steps, target)) return true
    }
  }
  return false
}

export function collectMouseOffsets(steps = []) {
  const offsets = []
  if (!Array.isArray(steps)) return offsets
  for (const [i, item] of steps.entries()) {
    if (item?.kind === 'mouse' && (item.target ?? 'hit') === 'hit') {
      offsets.push({
        step: i + 1,
        dx: item.dx ?? 0,
        dy: item.dy ?? 0,
      })
    }
  }
  return offsets
}

export function collectTriggers(task) {
  const list = []
  if (!task) return list

  if (task.trigger && task.trigger.kind !== 'always') {
    const trigLabel = triggerLabel(task.trigger.kind)
    list.push({
      id: 'root',
      label: `任务触发 · ${trigLabel}`,
      trigger: task.trigger,
      stepPath: [],
      mouseOffsets: collectMouseOffsets(task.actions),
    })
  }

  function walk(steps, prefixPath, prefixLabel) {
    if (!Array.isArray(steps)) return
    for (const [i, step] of steps.entries()) {
      if (!step) continue
      const path = [...prefixPath, i]
      const indexLabel = prefixLabel ? `${prefixLabel}.${i + 1}` : `${i + 1}`

      if (step.kind === 'ifDetected' || step.kind === 'waitUntil') {
        const blockLabel = step.name || actions[step.kind] || step.kind
        const trigLabel = triggerLabel(step.trigger?.kind) || ''
        list.push({
          id: path.join('.'),
          label: `步骤 ${indexLabel} · ${blockLabel}${trigLabel ? ` (${trigLabel})` : ''}`,
          trigger: step.trigger,
          stepPath: path,
          mouseOffsets: collectMouseOffsets(step.then),
        })
        walk(step.then, [...path, 'then'], indexLabel)
        if (step.kind === 'ifDetected') {
          walk(step.otherwise, [...path, 'otherwise'], indexLabel)
        } else {
          walk(step.onTimeout || step.on_timeout, [...path, 'onTimeout'], indexLabel)
        }
      } else if (step.kind === 'repeat') {
        walk(step.steps, [...path, 'steps'], indexLabel)
      }
    }
  }

  walk(task.actions, [], '')
  return list
}

export function summarizeTaskTrigger(task) {
  if (!task) return ''
  const entries = collectTriggers(task)
  if (task.trigger && task.trigger.kind !== 'always') {
    const rootName = triggerLabel(task.trigger.kind)
    const blockCount = entries.length - 1
    return blockCount > 0 ? `${rootName} + ${blockCount} 个条件块` : rootName
  }
  if (entries.length === 0) return '顺序执行'
  if (entries.length === 1) {
    const kind = entries[0].trigger?.kind
    return triggerLabel(kind) || '条件触发'
  }
  return `${entries.length} 个条件块`
}

function locate(event, frame, edge) {
  const rect = event.currentTarget.getBoundingClientRect()
  const map = (n, start, length, size) => {
    const position = ((n - start) * size) / length
    return Math.max(0, edge ? Math.min(size, Math.round(position)) : Math.min(size - 1, Math.floor(position)))
  }
  return {
    x: map(event.clientX, rect.left, rect.width, frame.width),
    y: map(event.clientY, rect.top, rect.height, frame.height),
  }
}

export function pixel(event, frame) {
  return locate(event, frame, false)
}

// A crop ends at a pixel boundary, including the edge after the last pixel.
export function cropEdge(event, frame) {
  return locate(event, frame, true)
}

export function cropBox(a, b) {
  if (a.x === b.x || a.y === b.y) return null
  return {
    x: Math.min(a.x, b.x),
    y: Math.min(a.y, b.y),
    width: Math.abs(a.x - b.x),
    height: Math.abs(a.y - b.y),
  }
}

export function clampRegion(box, frame) {
  if (!box || !frame || !frame.width || !frame.height) return null
  const x1 = Math.max(0, Math.min(frame.width, Math.round(box.x)))
  const y1 = Math.max(0, Math.min(frame.height, Math.round(box.y)))
  const x2 = Math.max(0, Math.min(frame.width, Math.round(box.x + box.width)))
  const y2 = Math.max(0, Math.min(frame.height, Math.round(box.y + box.height)))
  const width = x2 - x1
  const height = y2 - y1
  if (width <= 0 || height <= 0) return null
  return { x: x1, y: y1, width, height }
}

// Keep in sync with MAX_ACTION_DEPTH in core/src/model.rs.
export const MAX_ACTION_DEPTH = 8

export function fitsStepDepth(steps, depth) {
  return steps.every(step => depth < MAX_ACTION_DEPTH &&
    ['then', 'otherwise', 'steps', 'onTimeout'].every(key =>
      !Array.isArray(step[key]) || fitsStepDepth(step[key], depth + 1)))
}

const BLOCK_KEY = 'waytok.blocks.v1'

export function loadBlocks(storage = localStorage) {
  const blocks = JSON.parse(storage.getItem(BLOCK_KEY) ?? '[]')
  if (!Array.isArray(blocks) || !blocks.every(block =>
    typeof block?.name === 'string' && Array.isArray(block.steps) && block.steps.length)) {
    throw new Error('本地预制块格式错误')
  }
  return blocks
}

export function saveBlocks(blocks, storage = localStorage) {
  storage.setItem(BLOCK_KEY, JSON.stringify(blocks))
}
