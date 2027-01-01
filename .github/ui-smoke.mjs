// Drive the production Vue bundle against a memory-only IPC adapter.
import { preview } from 'vite'
import { readFile, writeFile, unlink, mkdtemp, rm } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { spawn } from 'node:child_process'
import { once } from 'node:events'
import assert from 'node:assert/strict'

async function scenario() {
  let requestClose, destroyed = false, crop
  const canvas = document.createElement('canvas')
  canvas.width = 500
  canvas.height = 400
  let running = false, tasks = [], started, inspected
  window.__TAURI_INTERNALS__ = {
    metadata: {currentWindow:{label:'main'}},
    transformCallback: fn => fn,
    async invoke(name, args) {
      switch (name) {
        case 'plugin:event|listen': requestClose = args.handler; return 1
        case 'plugin:window|destroy': destroyed = true; return
        case 'sessions': return ['wayland-1','wayland-2'].map(name => ({ name, online:true, keyboard:true, capture:true, mouse:true }))
        case 'tasks': return tasks
        case 'status': return { running, name:started?.name, phase:running?'检测中':'', logs:[] }
        case 'inspect':
          inspected = args
          return {
            width: 500, height: 400, url: canvas.toDataURL(),
            hit:{x:400,y:300}, targets:[{step:1,position:[410,300]}, {step:3,position:null}]
          }
        case 'save_template': crop = new DataView(args.buffer); return '/demo/template.png'
        case 'save': tasks = args.items; return
        case 'start': started = args.task; running = true; return
        case 'stop': running = false; return
        default: throw new Error(name)
      }
    }
  }
  await new Promise(resolve => window.addEventListener('load', resolve))
  const tick = () => new Promise(resolve => setTimeout(resolve,50))
  async function click(name) {
    const btn = [...document.querySelectorAll('button')].find(el => el.innerText.trim()===name)
    if (!btn || btn.matches(':disabled')) throw new Error(name)
    btn.click()
    await tick()
  }
  function edit(el, value) {
    if (el.matches(':disabled')) throw new Error('disabled input')
    el.value = value
    el.dispatchEvent(new Event(el.tagName==='SELECT'?'change':'input', {bubbles:true}))
  }
  await tick()
  await click('图片模板')
  await click('框选模板')
  const img = document.querySelector('.shot img')
  await img.decode()
  const {left, top, width, height} = img.getBoundingClientRect()
  for (const [type, x, y] of [['pointerdown',0,0],['pointermove',0.6,0.5],['pointerup',0.6,0.5]]) {
    img.dispatchEvent(new PointerEvent(type, {clientX:left + x*width, clientY:top + y*height, pointerId:42}))
  }
  await tick()
  await click('保存模板')
  for (let i=0; !crop && i<60; i++) await tick()
  if (crop?.getUint32(16)!==300 || crop.getUint32(20)!==200) throw new Error(['crop size',crop?.getUint32(16),crop?.getUint32(20),width,height,document.querySelector('dialog[open]')?.innerText].join(' · '))
  await click('颜色')
  await click('添加动作')
  await click('等待')
  await click('保存')
  if (tasks[0]?.trigger.kind!=='color' || tasks[0]?.actions[1]?.kind!=='wait') throw new Error('draft')
  await click('运行')
  if (!running || started.display!=='wayland-1') throw new Error('start')
  const remove = document.querySelector('[title="删除任务"]')
  if (!remove.disabled) throw new Error('delete while running')
  edit(document.querySelector('.title'), '改名')
  await click('保存')
  if (tasks[0].name!=='改名' || started.name==='改名' || !remove.disabled) throw new Error('snapshot')
  await click('新建任务')
  edit(document.querySelector('.session select'), 'wayland-2')
  await click('添加动作')
  await click('等待')
  await click('添加动作')
  await click('鼠标')
  const offsets = document.querySelectorAll('article details input')
  edit(offsets[0], '10')
  edit(offsets[2], '-401')
  await click('保存')
  if (remove.disabled || tasks.length!==2 || tasks[0].display!=='wayland-2' || !running) throw new Error('edit other task')
  await click('试检测')
  if (inspected?.display!=='wayland-2' || JSON.stringify(inspected.offsets)!==JSON.stringify([
    {step:1,dx:10,dy:0}, {step:3,dx:-401,dy:0}
  ])) throw new Error('preview request')
  const modal = document.querySelector('dialog[open]')
  if (!modal?.innerText.includes('偏移超出画面') || modal.querySelector('.target')?.textContent!=='1') throw new Error('preview targets')
  modal.querySelector('[title="关闭"]').click()
  await tick()
  document.querySelector('nav button:last-child').click()
  await tick()
  if (!remove.disabled || document.querySelector('.title').value!=='改名') throw new Error('switch to running task')
  edit(document.querySelector('.title'), '保留草稿')
  await tick()
  const closeAttempt = requestClose({})
  await tick()
  await click('取消')
  await closeAttempt
  if (destroyed || !running || document.querySelector('.title').value!=='保留草稿') throw new Error('cancel close')
  await click('停止')
  const exit = requestClose({})
  await tick()
  await click('确认')
  await exit
  if (destroyed && !running && !remove.disabled) document.body.dataset.test='passed'
}

const html = await readFile('dist/index.html','utf8')
const target = 'dist/smoke.html'
const script = '('+scenario.toString()+`)().then(
  ()=>document.body.dataset.test || 'failed',
  e=>String(e.stack || e)
).then(result=>fetch('/__result',{method:'POST',body:result}))`
await writeFile(target, html.replace('<head>', '<head><script>'+script+'</script>'))
const profile = await mkdtemp(join(tmpdir(), 'waytok-smoke-'))
const {promise,resolve,reject} = Promise.withResolvers()
const server = await preview({
  preview:{host:'127.0.0.1',port:4173,strictPort:true},
  plugins:[{name:'smoke-result',configurePreviewServer(server) {
    server.middlewares.use('/__result', (req,res)=>{
      let data = ''
      req.on('data', chunk=>data+=chunk)
      req.on('end', ()=>{ res.end(); resolve(data) })
    })
  }}]
})
const browser = spawn('google-chrome', [
  '--headless','--disable-gpu','--no-first-run','--user-data-dir='+profile,'http://127.0.0.1:4173/smoke.html'
], {stdio:'ignore'})
const closed = once(browser, 'close')
browser.on('error', reject)
browser.on('close', code => reject(new Error('Chrome exited: '+code)))
const timeout = setTimeout(()=>reject(new Error('UI smoke timed out')),30000)
try {
  assert.equal(await promise, 'passed')
} finally {
  clearTimeout(timeout)
  browser.kill()
  await closed
  server.httpServer.close()
  await unlink(target)
  await rm(profile,{recursive:true,force:true,maxRetries:3})
}
