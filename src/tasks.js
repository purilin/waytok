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

export function pixel(event, frame) {
  const rect = event.currentTarget.getBoundingClientRect()
  const map = (n, start, length, size) => Math.min(size - 1, Math.max(0, Math.floor((n - start) * size / length)))
  return { x: map(event.clientX, rect.left, rect.width, frame.width), y: map(event.clientY, rect.top, rect.height, frame.height) }
}
