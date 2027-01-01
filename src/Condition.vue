<script setup>
import { ref, nextTick } from 'vue'
import { open } from '@tauri-apps/plugin-dialog'
import { invoke } from '@tauri-apps/api/core'
import { Crosshair, Pipette, Image, ScanFace, ScanSearch, FolderOpen, X } from 'lucide-vue-next'
import { trigger, triggers, pixel } from './tasks'
const t = defineModel({ required: true })
const props = defineProps({ display: String })
const emit = defineEmits(['error','busy'])
const icons = { point: Crosshair, color: Pipette, template: Image, yolo: ScanFace }
const waitForSwitch = ref(false), countdown = ref(0)
const frame = ref(null), modal = ref(null), busy = ref(false), picking = ref(false)
async function browse() {
  const model = t.value.kind === 'yolo'
  try {
    const file = await open({ filters: [{ name: model ? 'ONNX' : '图片', extensions: model ? ['onnx'] : ['png','jpg','jpeg'] }] })
    if (file) t.value.path = file
  } catch (err) { emit('error', err) }
}
async function inspect(pick) {
  busy.value = true
  emit('busy',true)
  picking.value = pick
  try {
    if (waitForSwitch.value) {
      for (countdown.value = 3; countdown.value > 0; countdown.value--) {
        await new Promise(resolve => setTimeout(resolve,1000))
      }
    }
    frame.value = await invoke('inspect', { display: props.display, trigger: pick ? null : t.value })
    await nextTick()
    modal.value.showModal()
  } catch (err) { emit('error', err) }
  finally { busy.value = false; emit('busy',false) }
}
function choose(e) {
  if (!picking.value) return
  const { x,y } = pixel(e,frame.value)
  if (t.value.kind === 'point') Object.assign(t.value,{x,y})
  else {
    const canvas = document.createElement('canvas')
    canvas.width = canvas.height = 1
    const ctx = canvas.getContext('2d')
    ctx.drawImage(e.currentTarget,x,y,1,1,0,0,1,1)
    t.value.hex = '#' + [...ctx.getImageData(0,0,1,1).data.slice(0,3)].map(c=>c.toString(16).padStart(2,'0')).join('')
  }
  modal.value.close()
}
</script>

<template>
  <section>
    <h2><span>1</span>触发条件</h2>
    <div class="tiles">
      <button type="button" v-for="(name,k) in triggers" :key="k" :class="{chosen:t.kind===k}" :disabled="busy"
        @click="t.kind!==k && (t=trigger(k))"><component :is="icons[k]"/>{{ name }}</button>
    </div>
    <div v-if="t.kind==='point'" class="row">
      <label>横坐标 X<input type="number" required min="0" v-model="t.x"></label>
      <label>纵坐标 Y<input type="number" required min="0" v-model="t.y"></label>
    </div>
    <label v-if="t.kind==='color'">目标颜色 · {{ t.hex }}<input type="color" v-model="t.hex"></label>
    <label v-if="'path' in t">{{ t.kind==='yolo' ? '检测模型' : '模板图片' }}
      <div class="line">
        <input required v-model="t.path" :placeholder="t.kind==='yolo'?'选择 .onnx 文件':'选择 PNG 或 JPEG'">
        <button type="button" class="icon" title="打开文件" @click="browse"><FolderOpen/></button>
      </div>
    </label>
    <template v-if="t.kind==='yolo'">
      <label>最低置信度 · {{ t.confidence }}%<input type="range" min="1" max="100" v-model.number="t.confidence"></label>
      <details>
        <summary>模型选项</summary>
        <div class="row">
          <label>类别编号<input type="number" min="0" placeholder="全部" :value="t.class" @input="t.class=$event.target.value===''?null:$event.target.valueAsNumber"></label>
          <label>输入边长<input type="number" min="160" max="1536" required v-model="t.size"></label>
        </div>
      </details>
    </template>
    <label v-if="'tolerance' in t">颜色容差 · ±{{ t.tolerance }}<input v-model.number="t.tolerance" type="range" min="0" max="80"></label>
    <div class="line wrap">
      <button type="button" v-if="['point','color'].includes(t.kind)" class="tonal" @click="inspect(true)" :disabled="busy||!display">
        <Crosshair/>{{ t.kind==='point'?'画面选点':'画面取色' }}
      </button>
      <button type="button" class="outline" @click="inspect(false)" :disabled="busy||!display"><ScanSearch/>{{busy?'读取中…':'试检测'}}</button>
    </div>
    <label class="line"><input type="checkbox" v-model="waitForSwitch">留 3 秒切换窗口再截图</label>
    <small>{{countdown ? countdown+' 秒后截图，请切换到目标窗口' : '仅截取画面，不执行动作。'}}</small>
    <dialog ref="modal" @close="frame=null">
      <template v-if="frame">
        <div class="line">
          <b v-if="picking">点击画面{{t.kind==='point'?'选择位置':'提取颜色'}}</b>
          <b v-else-if="frame.hit">已命中 ({{frame.hit.x}}, {{frame.hit.y}}) {{ t.kind==='yolo'?Math.round(frame.hit.score*100)+'%':'' }}</b>
          <b v-else>未找到目标</b>
          <small>{{frame.width}} × {{frame.height}}</small><div class="spacer"></div>
          <button type="button" class="icon" title="关闭" @click="modal.close()"><X/></button>
        </div>
        <div class="shot">
          <img :src="frame.url" alt="会话截图" @click="choose" :class="{pick:picking}">
          <i v-if="frame.hit" :style="{left:frame.hit.x/frame.width*100+'%',top:frame.hit.y/frame.height*100+'%'}"></i>
        </div>
      </template>
    </dialog>
  </section>
</template>
