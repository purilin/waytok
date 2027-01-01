export const triggers = { point: '固定位置', color: '颜色', template: '图片模板', yolo: 'YOLO' }
export const actions = { mouse: '鼠标', key: '组合键', text: '输入文字', wait: '等待', command: '命令' }

export function trigger(kind) {
  return { kind, ...{
    point: { x: 400, y: 300 },
    color: { hex: '#1c8063', tolerance: 10 },
    template: { path: '', tolerance: 12 },
    yolo: { path: '', class: null, confidence: 60, size: 640 },
  }[kind] }
}

export function action(kind) {
  return { kind, ...{
    mouse: { button: 'left', dx: 0, dy: 0 },
    key: { chord: 'Return' },
    text: { text: '' },
    wait: { ms: 500 },
    command: { script: '' },
  }[kind] }
}

export function newTask(display, name = '新建任务') {
  return {
    id: crypto.randomUUID(), name, display, trigger: trigger('point'),
    actions: [action('mouse')], interval: 1000, delay: 3000, count: 1, edge: false,
  }
}

function locate(event, frame, edge) {
  const rect = event.currentTarget.getBoundingClientRect()
  const map = (n, start, length, size) => {
    const position = (n - start) * size / length
    return Math.max(0, edge ? Math.min(size, Math.round(position)) : Math.min(size - 1, Math.floor(position)))
  }
  return { x: map(event.clientX, rect.left, rect.width, frame.width), y: map(event.clientY, rect.top, rect.height, frame.height) }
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
    x: Math.min(a.x,b.x), y: Math.min(a.y,b.y),
    width: Math.abs(a.x-b.x), height: Math.abs(a.y-b.y)
  }
}
