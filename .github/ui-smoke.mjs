// Drive the production Vue bundle against a memory-only IPC adapter.
import { preview } from 'vite'
import { readFile, writeFile, unlink, mkdtemp, rm } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { spawn } from 'node:child_process'
import { once } from 'node:events'
import assert from 'node:assert/strict'

async function scenario() {
  let requestClose
  let destroyed = false
  let croppedRegion = null
  let cropPng = null
  const canvas = document.createElement('canvas')
  canvas.width = 500
  canvas.height = 400
  const ctx = canvas.getContext('2d')
  ctx.fillStyle = '#1a6585'
  ctx.fillRect(0, 0, 500, 400)
  let running = false
  let tasks = []
  let started = null
  let inspected = null
  const inspectCalls = []
  let liveRequest
  let liveFrames = 0
  let liveStops = 0
  const bytes = Uint8Array.from(atob(canvas.toDataURL('image/jpeg').split(',')[1]), c => c.charCodeAt(0))

  window.__TAURI_INTERNALS__ = {
    metadata: { currentWindow: { label: 'main' } },
    transformCallback: (fn) => fn,
    async invoke(name, args) {
      switch (name) {
        case 'plugin:event|listen':
          requestClose = args.handler
          return 1
        case 'plugin:window|destroy':
          destroyed = true
          return
        case 'sessions':
          return ['wayland-1', 'wayland-2'].map((name) => ({
            name,
            online: true,
            keyboard: true,
            capture: true,
            mouse: true,
          }))
        case 'tasks':
          return tasks
        case 'status':
          return {
            running,
            name: started?.name || '',
            phase: running ? '检测中' : '',
            cycles: running ? 1 : 0,
            fired: 0,
            logs: [],
          }
        case 'wallpaper_theme':
          return {
            path: args?.path || '/demo/wall.jpg',
            source: 'Noctalia',
            seed: '#3b7dd8',
            palette: ['#3b7dd8', '#984061', '#146754'],
            thumbnail: canvas.toDataURL(),
          }
        case 'live_frame': {
          liveFrames++
          liveRequest = args
          const x = 350 + liveFrames % 10
          const hit = args.trigger ? {x: x + 50, y: 300, score: 0.96, bbox: {x, y: 260, width: 100, height: 80}} : null
          const meta = new TextEncoder().encode(JSON.stringify({
            width: 500, height: 400, hit, hits: hit ? [hit] : [], note: '', elapsed_ms: 0,
            targets: hit ? [{step: 1, position: [410, 300]}, {step: 3, position: null}] : [],
          }))
          const data = new Uint8Array(4 + meta.length + bytes.length)
          new DataView(data.buffer).setUint32(0, meta.length, true)
          data.set(meta, 4)
          data.set(bytes, 4 + meta.length)
          return data.buffer
        }
        case 'live_stop':
          liveStops++
          return
        case 'inspect':
          inspected = args
          inspectCalls.push(args)
          return {
            width: 500,
            height: 400,
            url: canvas.toDataURL(),
            hit: { x: 400, y: 300, score: 0.96, bbox: { x: 350, y: 260, width: 100, height: 80 } },
            best: { x: 400, y: 300, score: 0.96, bbox: { x: 350, y: 260, width: 100, height: 80 } },
            hits: [{ x: 400, y: 300, score: 0.96, bbox: { x: 350, y: 260, width: 100, height: 80 } }],
            region: args.trigger?.region ?? null,
            elapsed_ms: 12,
            note: 'mock detection ok',
            targets: [
              { step: 1, position: [410, 300] },
              { step: 3, position: null },
            ],
            palette: ['#146754', '#5f52a3', '#9c4328'],
          }
        case 'crop_cached_frame':
          croppedRegion = args.region
          return '/demo/template.png'
        case 'save_template':
          cropPng = new DataView(args.buffer)
          return '/demo/template.png'
        case 'save':
          tasks = args.items
          return
        case 'start':
          started = args.task
          running = true
          return
        case 'stop':
          running = false
          return
        default:
          throw new Error('unexpected invoke: ' + name)
      }
    },
  }

  await new Promise((resolve) => window.addEventListener('load', resolve))
  const tick = (ms = 40) => new Promise((resolve) => setTimeout(resolve, ms))

  async function waitFor(fn, label, tries = 120) {
    for (let i = 0; i < tries; i++) {
      const result = fn()
      if (result) return result
      await tick(30)
    }
    throw new Error('timeout waiting for: ' + label + ' · ' + document.body.innerText.slice(-800))
  }

  async function click(matcher, root = document) {
    const btn = await waitFor(() => {
      const buttons = [...root.querySelectorAll('button')]
      return buttons.find((el) => {
        if (el.matches(':disabled') || !el.getClientRects().length) return false
        const text = el.innerText.trim()
        return matcher instanceof RegExp ? matcher.test(text) : text === matcher
      })
    }, String(matcher))
    btn.click()
    await tick()
    return btn
  }

  function edit(el, value) {
    if (!el || el.matches(':disabled')) throw new Error('disabled or missing input')
    el.value = value
    el.dispatchEvent(new Event(el.tagName === 'SELECT' ? 'change' : 'input', { bubbles: true }))
  }

  async function dragOnImage(img, x1, y1, x2, y2, pointerId) {
    await img.decode()
    const { left, top, width, height } = img.getBoundingClientRect()
    for (const [type, x, y] of [
      ['pointerdown', x1, y1],
      ['pointermove', x2, y2],
      ['pointerup', x2, y2],
    ]) {
      img.dispatchEvent(
        new PointerEvent(type, {
          button: 0,
          clientX: left + x * width,
          clientY: top + y * height,
          pointerId,
        }),
      )
    }
    await tick()
  }

  // 1. Switch to template trigger in default ifDetected block -> crop 300x200 template in PreviewView
  await click('分屏视图', document.querySelector('.view-tabs'))
  await waitFor(() => liveFrames >= 2 && document.querySelector('.shot-stage img')?.src.startsWith('blob:'), 'live stream')
  if (document.querySelector('.scan-overlay') || document.querySelector('#editor fieldset').disabled) {
    throw new Error('live stream locked the editor')
  }
  await click('定格')
  await waitFor(() => liveStops && inspected?.reuseFrame, 'freeze stream')
  await click('编辑流程', document.querySelector('.view-tabs'))
  await click('画面选点', document.querySelector('#editor'))
  const pointImg = await waitFor(() => document.querySelector('.shot-stage img'), 'mouse point')
  await tick(280)
  const rect = pointImg.getBoundingClientRect()
  pointImg.dispatchEvent(new MouseEvent('click', {clientX: rect.left + rect.width * 0.3, clientY: rect.top + rect.height * 0.4}))
  await click('编辑流程', document.querySelector('.view-tabs'))
  await waitFor(() => document.querySelector('.notice')?.textContent.includes('已设置鼠标坐标'), 'mouse point confirmation')
  await click('识别画面后点击', document.querySelector('.starter-strip'))
  await click('确认', document.querySelector('dialog[open]'))
  await click('图片模板', document.querySelector('#editor'))
  await click('框选模板')
  let img = await waitFor(() => document.querySelector('.shot-stage img'), 'preview image for crop')
  await dragOnImage(img, 0, 0, 0.6, 0.5, 42)
  await click(/^保存为模板/, await waitFor(() => document.querySelector('.crop-floating-bar'), 'crop bar'))
  await waitFor(() => croppedRegion || cropPng, 'crop IPC result')
  if (croppedRegion) {
    if (croppedRegion.width !== 300 || croppedRegion.height !== 200) {
      throw new Error('unexpected crop_cached_frame region: ' + JSON.stringify(croppedRegion))
    }
  } else if (cropPng?.getUint32(16) !== 300 || cropPng.getUint32(20) !== 200) {
    throw new Error(`unexpected save_template PNG size: ${cropPng?.getUint32(16)}x${cropPng?.getUint32(20)}`)
  }

  // 2. Drag a detection region (ROI) in PreviewView -> verify region updated & inspect re-invoked with reuseFrame: true
  await click('框选检测区域', document.querySelector('.preview-toolbar'))
  const beforeRoiCalls = inspectCalls.length
  img = await waitFor(() => document.querySelector('.shot-stage img'), 'preview image for ROI')
  await dragOnImage(img, 0.1, 0.2, 0.7, 0.8, 43)
  await waitFor(() => inspectCalls.length > beforeRoiCalls, 'inspect after ROI drag')
  if (
    inspected?.reuseFrame !== true ||
    inspected?.trigger?.region?.x !== 50 ||
    inspected?.trigger?.region?.y !== 80 ||
    inspected?.trigger?.region?.width !== 300 ||
    inspected?.trigger?.region?.height !== 240
  ) {
    throw new Error('unexpected ROI inspect call: ' + JSON.stringify(inspected))
  }
  await waitFor(() => document.querySelector('.roi-box'), 'roi-box overlay')

  // 3. Return to editor, switch trigger to color, add nested wait & repeat block, save
  await click('编辑流程', document.querySelector('.view-tabs'))
  await waitFor(() => document.querySelector('#editor'), 'editor form')
  await click('颜色', document.querySelector('#editor'))
  const nestedBar = (await click('添加子步骤')).closest('.add-step-bar')
  await click('等待', nestedBar)
  const rootBar = (await click('添加步骤')).closest('.add-step-bar')
  await click('循环步骤块', rootBar)
  const restartBar = (await click('添加步骤')).closest('.add-step-bar')
  await click('从头开始', restartBar)
  edit(document.querySelector('.step-name'), '寻找按钮')
  document.querySelector('[title="保存为预制块"]').click()
  const library = await waitFor(() => document.querySelector('dialog.block-library[open]'), 'block library')
  edit(library.querySelector('input'), '识别动作')
  await click('保存', library)
  await click('插入', library)
  await click('保存')
  if (tasks[0]?.actions?.[2]?.kind !== 'restart' || tasks[0]?.actions?.[3]?.name !== '寻找按钮') {
    throw new Error('restart or reusable block missing')
  }
  if (
    tasks[0]?.actions?.[0]?.trigger?.kind !== 'color' ||
    tasks[0]?.actions?.[0]?.trigger?.region?.width !== 300 ||
    tasks[0]?.actions?.[0]?.trigger?.region?.height !== 240 ||
    tasks[0]?.actions?.[0]?.then?.[1]?.kind !== 'wait' ||
    tasks[0]?.actions?.[1]?.kind !== 'repeat'
  ) {
    throw new Error('unexpected saved task structure: ' + JSON.stringify(tasks[0]))
  }

  // 4. Run, verify delete disabled & snapshot isolation when editing while running
  await click('运行')
  if (!running || started?.display !== 'wayland-1') throw new Error('start failed')
  const remove = document.querySelector('[title="删除任务"]')
  if (!remove?.disabled) throw new Error('delete must be disabled while running')
  edit(document.querySelector('.title'), '改名')
  await click('保存')
  if (tasks[0].name !== '改名' || started.name === '改名' || !remove.disabled) {
    throw new Error('snapshot isolation failed')
  }

  // 5. Create new task on wayland-2, add mouse offsets, save, and run preview detection
  await click('新建任务')
  await click('识别画面后点击', document.querySelector('.starter-strip'))
  await click('颜色', document.querySelector('#editor'))
  document.querySelector('.session [role="combobox"]').click()
  const session = await waitFor(() => [...document.querySelectorAll('[role="option"]')].find(el => el.textContent.includes('wayland-2')), 'session menu')
  session.click()
  await tick()
  const subBar1 = (await click('添加子步骤')).closest('.add-step-bar')
  await click('等待', subBar1)
  const subBar2 = (await click('添加子步骤')).closest('.add-step-bar')
  await click('鼠标', subBar2)
  const offsets = document.querySelectorAll('.step-card details input')
  if (offsets.length !== 4) throw new Error('expected 4 mouse offset inputs, got ' + offsets.length)
  edit(offsets[0], '10')
  edit(offsets[2], '-401')
  await click('保存')
  if (remove.disabled || tasks.length !== 2 || tasks[0].display !== 'wayland-2' || !running) {
    throw new Error('edit other task failed')
  }

  // 5b. Verify toggling a mouse step to 原地点击 cleanly hides its offset <details> inputs, then restore
  const firstMouseCard = document.querySelector('.step-card.kind-mouse')
  await click(/原地点击/, firstMouseCard)
  const offsetsAfterCurrent = document.querySelectorAll('.step-card details input')
  if (offsetsAfterCurrent.length !== 2) {
    throw new Error('expected 2 mouse offset inputs after switching one to 原地点击, got ' + offsetsAfterCurrent.length)
  }
  await click(/移动到命中点/, firstMouseCard)
  const offsetsRestored = document.querySelectorAll('.step-card details input')
  if (offsetsRestored.length !== 4) {
    throw new Error('expected 4 mouse offset inputs restored, got ' + offsetsRestored.length)
  }

  const beforePreview = liveFrames
  await click('预览检测', document.querySelector('.trigger-fields'))
  await waitFor(() => liveFrames >= beforePreview + 3 && liveRequest?.trigger, 'live trigger preview during run')
  if (
    liveRequest?.display !== 'wayland-2' ||
    JSON.stringify(liveRequest.offsets) !==
      JSON.stringify([
        { step: 1, dx: 10, dy: 0 },
        { step: 3, dx: -401, dy: 0 },
      ])
  ) {
    throw new Error('unexpected preview request: ' + JSON.stringify(liveRequest))
  }
  const box = await waitFor(() => document.querySelector('.hit-bbox'), '.hit-bbox overlay')
  const initialLeft = box.style.left
  await waitFor(() => box.isConnected && box.style.left !== initialLeft, 'moving target overlay')
  await click('实时叠加检测')
  await waitFor(() => !document.querySelector('.hit-bbox'), 'hide live overlays')
  await click('实时叠加检测')
  await waitFor(() => document.querySelector('.hit-bbox'), 'restore live overlays')
  const targetMarker = await waitFor(() => document.querySelector('.target-marker'), '.target-marker')
  const inspector = document.querySelector('.preview-inspector')
  if (targetMarker.textContent.trim() !== '1' || !inspector?.innerText.includes('偏移超出画面')) {
    throw new Error('preview target markers/warning mismatch: ' + inspector?.innerText)
  }

  // 6. Switch Dynamic Color Studio seed + Sync Wallpaper theme
  const primaryBefore = document.documentElement.style.getPropertyValue('--md-primary').trim()
  await click(/动态配色/, document.querySelector('aside'))
  const popover = await waitFor(() => document.querySelector('.theme-popover'), 'theme popover')
  await click('暮光鸢尾', popover)
  const primaryAfter = document.documentElement.style.getPropertyValue('--md-primary').trim()
  if (!primaryAfter || primaryAfter === primaryBefore) {
    throw new Error(`dynamic color seed did not update --md-primary (${primaryBefore} -> ${primaryAfter})`)
  }
  if (!document.querySelector('.theme-trigger')?.innerText.includes('#5f52a3')) {
    throw new Error('theme trigger seed label did not update')
  }
  await click('同步壁纸', popover)
  await waitFor(
    () => document.querySelector('.theme-trigger')?.innerText.includes('#3b7dd8'),
    'wallpaper seed applied to theme trigger',
  )
  const primaryAfterWall = document.documentElement.style.getPropertyValue('--md-primary').trim()
  if (!primaryAfterWall || primaryAfterWall === primaryAfter) {
    throw new Error(`wallpaper sync did not update --md-primary (${primaryAfter} -> ${primaryAfterWall})`)
  }
  popover.querySelector('[title="关闭"]').click()
  await tick()

  // 7. Switch back to editor & running task, test unsaved draft close confirmation (cancel & confirm)
  await click('编辑流程', document.querySelector('.view-tabs'))
  await waitFor(() => document.querySelector('#editor'), 'editor form return')
  document.querySelector('nav button:last-child').click()
  await waitFor(() => document.querySelector('.title')?.value === '改名', 'switch to running task')
  if (!remove.disabled) throw new Error('delete should be disabled on running task')

  edit(document.querySelector('.title'), '保留草稿')
  await tick()
  const closeAttempt = requestClose({})
  const cancelDialog = await waitFor(() => document.querySelector('dialog[open]'), 'close confirm cancel dialog')
  await click('取消', cancelDialog)
  await closeAttempt
  if (destroyed || !running || document.querySelector('.title').value !== '保留草稿') {
    throw new Error('cancel close failed')
  }

  await click('停止')
  const exit = requestClose({})
  const confirmDialog = await waitFor(() => document.querySelector('dialog[open]'), 'close confirm exit dialog')
  await click('确认', confirmDialog)
  await exit
  if (destroyed && !running && !remove.disabled) {
    document.body.dataset.test = 'passed'
  }
}

const html = await readFile('dist/index.html', 'utf8')
const target = 'dist/smoke.html'
const script =
  '(' +
  scenario.toString() +
  `)().then(
  ()=>document.body.dataset.test || 'failed',
  e=>String(e.stack || e)
).then(result=>fetch('/__result',{method:'POST',body:result}))`
await writeFile(target, html.replace('<head>', '<head><script>' + script + '</script>'))
const profile = await mkdtemp(join(tmpdir(), 'waytok-smoke-'))
const { promise, resolve, reject } = Promise.withResolvers()
const server = await preview({
  preview: { host: '127.0.0.1', port: 4173, strictPort: true },
  plugins: [
    {
      name: 'smoke-result',
      configurePreviewServer(server) {
        server.middlewares.use('/__result', (req, res) => {
          let data = ''
          req.on('data', (chunk) => (data += chunk))
          req.on('end', () => {
            res.end()
            resolve(data)
          })
        })
      },
    },
  ],
})
const chrome = process.env.CHROME || 'google-chrome'
const browser = spawn(
  chrome,
  ['--headless', '--disable-gpu', '--no-first-run', '--user-data-dir=' + profile, 'http://127.0.0.1:4173/smoke.html'],
  { stdio: 'ignore' },
)
const closed = once(browser, 'close')
browser.on('error', reject)
browser.on('close', (code) => reject(new Error('Chrome exited: ' + code)))
const timeout = setTimeout(() => reject(new Error('UI smoke timed out')), 30000)
try {
  assert.equal(await promise, 'passed')
} finally {
  clearTimeout(timeout)
  browser.kill()
  await closed
  server.httpServer.close()
  await unlink(target)
  await rm(profile, { recursive: true, force: true, maxRetries: 3 })
}
