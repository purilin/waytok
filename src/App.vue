<script setup>
import { computed, onMounted, onUnmounted, ref } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { Plus, Monitor, RefreshCw, Copy, Trash2, Play, Square, Check, Activity, X, Layers, Clock3, Save } from 'lucide-vue-next'
import { newTask, triggers } from './tasks'
import Condition from './Condition.vue'
import Actions from './Actions.vue'

const list = ref([]), screens = ref([]), task = ref(newTask('')), state = ref({ logs: [] })
const ready = ref(false), pending = ref(false), refreshing = ref(false), notice = ref('')
const editor = ref(), confirmBox = ref(), question = ref(''), logs = ref()
const selected = computed(()=>screens.value.find(s=>s.name===task.value.display))
const saved = computed(()=>list.value.find(t=>t.id===task.value.id))
const baseline = ref('')
const dirty = computed(()=>JSON.stringify(task.value)!==baseline.value)
const inspecting = ref(false)
const locked = computed(()=>!ready.value||pending.value||inspecting.value||state.value.running)
const unavailable = computed(()=>{
  const d = selected.value
  if (!d?.online) return '会话不可用，请刷新或选择其他会话'
  if (!d.mouse && task.value.actions.some(a=>a.kind==='mouse')) return '会话未公布虚拟鼠标协议'
  if (!d.keyboard && task.value.actions.some(a=>['key','text'].includes(a.kind))) return '会话未公布虚拟键盘协议'
  if (!d.capture) return '未发现截图协议，请先试检测'
  return ''
})
let timer, notification
function tell(msg) {
  notice.value=String(msg)
  clearTimeout(notification)
  notification=setTimeout(()=>notice.value='',5500)
}
function ask(msg) {
  question.value=msg
  confirmBox.value.returnValue=''
  confirmBox.value.showModal()
  return new Promise(resolve=>confirmBox.value.onclose=()=>resolve(confirmBox.value.returnValue==='yes'))
}
async function refresh() {
  refreshing.value=true
  try {
    screens.value=await invoke('sessions')
    if (!task.value.display) task.value.display=screens.value[0]?.name||''
  }
  catch(err){ tell(err) }
  finally { refreshing.value=false }
}
function load(item) {
  task.value=item ? JSON.parse(JSON.stringify(item)) : newTask(screens.value[0]?.name||'')
  baseline.value=JSON.stringify(task.value)
}
async function select(item) {
  if (!dirty.value || await ask('放弃尚未保存的修改？')) load(item)
}
function duplicate() {
  task.value.id=crypto.randomUUID()
  task.value.name+=' 副本'
  tell('已复制为草稿')
}
async function remove() {
  if(!await ask('删除「'+saved.value.name+'」和未保存的修改？')) return
  await guard(async()=>{
    const items=list.value.filter(t=>t.id!==task.value.id)
    await invoke('save',{items,expected:list.value})
    list.value=items
    load(items[0])
  })
}
async function guard(fn) {
  if(locked.value) return
  pending.value=true
  try { await fn() } catch(err){ tell(err) }
  finally { pending.value=false }
}
async function commit(run) {
  if(!editor.value.reportValidity()) return
  if(!task.value.name.trim() || !task.value.actions.length) return tell('需要任务名称和至少一个动作')
  if (run && unavailable.value && selected.value?.online && selected.value?.capture) {
    return tell(unavailable.value + '，请更换会话或移除对应动作')
  }
  if(run && task.value.actions.some(a=>a.kind==='command') && !await ask('将以当前用户执行任务中的 Shell 命令，确认已检查内容？')) return
  await guard(async()=>{
    const snapshot=JSON.parse(JSON.stringify(task.value))
    const items=saved.value?list.value.map(t=>t.id===snapshot.id?snapshot:t):[snapshot,...list.value]
    await invoke('save',{items,expected:list.value})
    list.value=items
    baseline.value=JSON.stringify(snapshot)
    if(run) {
      await invoke('start',{task:snapshot})
      await update()
    } else tell('任务已保存')
  })
}
async function update(){ state.value=await invoke('status') }
async function stop(){
  try { await invoke('stop'); await update() } catch(err){ tell(err) }
}
function escape(e){ if(e.key==='Escape' && state.value.running) stop() }
onMounted(async()=>{
  window.addEventListener('keydown',escape)
  try {
    await refresh()
    list.value=await invoke('tasks')
    load(list.value[0])
    await update()
    ready.value=true
    timer=setInterval(()=>update().catch(tell),400)
  } catch(err){ notice.value=String(err) }
})
onUnmounted(()=>{
  clearInterval(timer)
  clearTimeout(notification)
  window.removeEventListener('keydown',escape)
})
</script>

<template>
  <aside>
    <div class="brand"><img width="36" height="36" alt="" src="../src-tauri/icons/icon.png">Waytok</div>
    <button class="new" :disabled="locked" @click="select()"><Plus/>新建任务</button>
    <div class="caption">任务库 <span>{{list.length}}</span></div>
    <nav>
      <button v-for="item in list" :key="item.id" :class="{active:item.id===task.id}" :disabled="locked" @click="select(item)">
        <Layers/><div><b>{{item.name}}</b><small>{{triggers[item.trigger.kind]}} · {{item.display}}</small></div>
      </button>
      <small v-if="!list.length" class="empty">保存后，任务会出现在这里。</small>
    </nav>
    <div class="spacer"></div>
    <button class="log" @click="logs.showModal()"><Activity/>运行记录</button>
    <small class="hint">窗口内按 Esc 停止</small>
  </aside>
  <main>
    <header class="line">
      <div class="spacer">
        <small>{{ saved?'编辑任务':'新任务' }} {{dirty?' · 未保存':''}}</small>
        <input class="title" form="editor" aria-label="任务名称" required maxlength="60" v-model="task.name" :disabled="locked">
      </div>
      <button class="icon" title="复制任务" :disabled="locked" @click="duplicate"><Copy/></button>
      <button class="icon" title="删除任务" :disabled="locked||!saved" @click="remove"><Trash2/></button>
      <button class="outline" :disabled="locked" @click="commit(false)"><Save/>保存</button>
      <button v-if="state.running" class="danger" @click="stop"><Square/>停止</button>
      <button v-else class="primary" :disabled="locked||!selected?.online" @click="commit(true)"><Play/>运行</button>
    </header>
    <button v-if="state.phase" class="status" :class="{live:state.running}" @click="logs.showModal()">
      <Activity/>{{state.name}} · {{state.phase}}<div class="spacer"></div>
      <span>检查 {{state.cycles}} · 执行 {{state.fired}}</span>
    </button>
    <form id="editor" ref="editor" @submit.prevent >
      <fieldset :disabled="locked">
        <div class="session line wrap">
          <Monitor/><b>目标会话</b>
          <select required aria-label="目标会话" v-model="task.display">
            <option v-if="!selected" :value="task.display">{{task.display||'选择会话'}} · 未连接</option>
            <option v-for="s in screens" :key="s.name" :value="s.name">{{s.name}}{{s.current?' · 当前':''}}{{s.online?'':' · 离线'}}</option>
          </select>
          <button type="button" class="icon" title="刷新会话" :disabled="refreshing" @click="refresh"><RefreshCw/></button>
          <span class="spacer"></span>
          <small v-if="unavailable" class="warning">{{unavailable}}</small>
          <small v-else class="line"><Check/>已连接</small>
        </div>
        <div class="grid">
          <div class="column">
            <Condition :key="task.id" v-model="task.trigger" :display="task.display" @error="tell" @busy="inspecting=$event"/>
            <section>
              <h2><Clock3/>运行节奏</h2>
              <div class="row">
                <label>启动等待 (ms)<input type="number" required min="0" max="3600000" v-model="task.delay"></label>
                <label>检查间隔 (ms)<input type="number" required min="100" max="3600000" v-model="task.interval"></label>
              </div>
              <div class="choices">
                <button type="button" v-for="ms in [250,1000,5000]" :key="ms" :class="{chosen:task.interval===ms}" @click="task.interval=ms">每 {{ms/1000}} 秒</button>
              </div>
              <div class="row align">
                <label>执行次数<input type="number" required min="0" max="4294967295" v-model="task.count"></label>
                <button type="button" class="outline" :class="{chosen:!task.count}" @click="task.count=task.count?0:1">{{task.count?'设为持续运行':'持续运行 ✓'}}</button>
              </div>
              <label v-if="task.trigger.kind!=='point'" class="line"><input type="checkbox" v-model="task.edge">目标消失后再次出现才触发</label>
            </section>
          </div>
          <Actions :key="task.id" v-model="task.actions"/>
        </div>
      </fieldset>
    </form>
  </main>
  <dialog ref="confirmBox" class="prompt">
    <h3>{{question}}</h3>
    <form method="dialog" class="line"><div class="spacer"></div><button>取消</button><button value="yes" class="primary">确认</button></form>
  </dialog>
  <dialog ref="logs" class="prompt">
    <div class="line"><h3>最近一次运行</h3><div class="spacer"></div><button class="icon" title="关闭" @click="logs.close()"><X/></button></div>
    <p v-if="!state.logs.length">还没有运行记录</p>
    <p v-for="(log,i) in state.logs" :key="i">{{log}}</p>
  </dialog>
  <button v-if="notice" role="status" class="notice" @click="notice=''">{{notice}}<X/></button>
</template>
