// Drive the production Vue bundle against a memory-only IPC adapter.
import { preview } from 'vite'
import { readFile, writeFile, unlink } from 'node:fs/promises'
import { execFile } from 'node:child_process'
import { promisify } from 'node:util'
import assert from 'node:assert/strict'

async function scenario() {
  let running = false, tasks = [], started
  window.__TAURI_INTERNALS__ = {
    async invoke(name, args) {
      switch (name) {
        case 'sessions': return [{ name:'wayland-1', online:true, keyboard:true, capture:true, mouse:true }]
        case 'tasks': return tasks
        case 'status': return { running, logs:[] }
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
    if (!btn || btn.disabled) throw new Error(name)
    btn.click()
    await tick()
  }
  await tick()
  await click('颜色')
  await click('添加动作')
  await click('等待')
  await click('保存')
  if (tasks[0]?.trigger.kind!=='color' || tasks[0]?.actions[1]?.kind!=='wait') throw new Error('draft')
  await click('运行')
  if (!running || started.display!=='wayland-1') throw new Error('start')
  await click('停止')
  if (!running) document.body.dataset.test='passed'
}

const html = await readFile('dist/index.html','utf8')
const target = 'dist/smoke.html'
await writeFile(target, html.replace('<head>', '<head><script>('+scenario.toString()+')().catch(e=>document.body.dataset.error=e.message)</script>'))
const server = await preview({preview:{host:'127.0.0.1',port:4173,strictPort:true}})
try {
  const {stdout} = await promisify(execFile)('google-chrome', [
    '--headless','--disable-gpu','--virtual-time-budget=3000','--dump-dom','http://127.0.0.1:4173/smoke.html'
  ],{timeout:30000})
  assert.ok(stdout.includes('data-test="passed"'),stdout.match(/<body[^>]*>/)?.[0])
} finally {
  server.httpServer.close()
  await unlink(target)
}
