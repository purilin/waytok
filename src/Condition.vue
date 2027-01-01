<script setup>
import { computed, ref, nextTick } from 'vue'
import { open } from '@tauri-apps/plugin-dialog'
import { invoke } from '@tauri-apps/api/core'
import { Crosshair, Pipette, Image, ScanFace, ScanSearch, FolderOpen, Crop, X } from 'lucide-vue-next'
import { trigger, triggers, pixel, cropBox, cropEdge } from './tasks'
const t = defineModel({ required: true })
const props = defineProps({ display: String, actions: { type: Array, default: () => [] } })
const emit = defineEmits(['error','busy'])
const icons = { point: Crosshair, color: Pipette, template: Image, yolo: ScanFace }
const waitForSwitch = ref(false), countdown = ref(0)
const frame = ref(null), modal = ref(null), busy = ref(false), picking = ref(false)
const condition = ref(null), photo = ref(null)
const cropping = computed(() => picking.value && t.value.kind === 'template')
const drag = ref(null), box = ref(null), cropError = ref('')
async function browse() {
  const model = t.value.kind === 'yolo'
  try {
    const file = await open({ filters: [{ name: model ? 'ONNX' : '图片', extensions: model ? ['onnx'] : ['png','jpg','jpeg'] }] })
    if (file) t.value.path = file
  } catch (err) { emit('error', err) }
}
async function inspect(pick) {
  const offsets = []
  if (!pick) {
    const invalid = condition.value.querySelector('input:invalid')
    if (invalid) {
      invalid.closest('details')?.setAttribute('open','')
      invalid.reportValidity()
      return
    }
    for (const [i, action] of props.actions.entries()) {
      if (action.kind !== 'mouse') continue
      const { dx, dy } = action
      if (![dx, dy].every(n => Number.isInteger(n) && n >= -2147483648 && n <= 2147483647)) {
        return emit('error', '请填写第 '+(i+1)+' 步的整数偏移')
      }
      offsets.push({ step: i+1, dx, dy })
    }
  }
  busy.value = true
  emit('busy',true)
  picking.value = pick
  try {
    if (waitForSwitch.value) {
      for (countdown.value = 3; countdown.value > 0; countdown.value--) {
        await new Promise(resolve => setTimeout(resolve,1000))
      }
    }
    frame.value = await invoke('inspect', { display: props.display, trigger: pick ? null : t.value, offsets })
    await nextTick()
    modal.value.showModal()
  } catch (err) { emit('error', err) }
  finally { busy.value = false; emit('busy',false) }
}
function marker(x, y) {
  return { left: (x+0.5)/frame.value.width*100+'%', top: (y+0.5)/frame.value.height*100+'%' }
}
function choose(e) {
  if (!picking.value || cropping.value) return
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
function startCrop(e) {
  if (!cropping.value || busy.value || drag.value || e.button !== 0) return
  if (e.isTrusted) e.currentTarget.setPointerCapture(e.pointerId)
  drag.value = { id: e.pointerId, start: cropEdge(e,frame.value) }
  box.value = null
  cropError.value = ''
}
function updateCrop(e) {
  if (drag.value?.id !== e.pointerId) return
  box.value = cropBox(drag.value.start, cropEdge(e,frame.value))
  if (e.type === 'pointerup') drag.value = null
}
function cancelCrop(e) {
  if (drag.value?.id === e.pointerId) drag.value = box.value = null
}
const selection = computed(() => {
  const { x,y,width,height } = box.value
  return {
    left: x/frame.value.width*100+'%', top: y/frame.value.height*100+'%',
    width: width/frame.value.width*100+'%', height: height/frame.value.height*100+'%'
  }
})
async function saveCrop() {
  if (!box.value || busy.value || drag.value) return
  busy.value = true
  emit('busy',true)
  try {
    const { x,y,width,height } = box.value
    const canvas = document.createElement('canvas')
    canvas.width = width
    canvas.height = height
    canvas.getContext('2d').drawImage(photo.value,x,y,width,height,0,0,width,height)
    const blob = await new Promise(resolve => canvas.toBlob(resolve,'image/png'))
    if (!blob) throw new Error('图片编码失败，请缩小选区')
    t.value.path = await invoke('save_template', new Uint8Array(await blob.arrayBuffer()))
    modal.value.close()
  } catch (err) { cropError.value = String(err) }
  finally { busy.value = false; emit('busy',false) }
}
function clearPreview() {
  frame.value = drag.value = box.value = null
  cropError.value = ''
}
</script>

<template>
  <section ref="condition">
    <h2><span>1</span>触发条件</h2>
    <div class="tiles">
      <button type="button" v-for="(name,k) in triggers" :key="k" :class="{chosen:t.kind===k}" :disabled="busy"
        @click="t.kind!==k && (t=trigger(k))"><component :is="icons[k]"/>{{ name }}</button>
    </div>
    <div v-if="t.kind==='point'" class="row">
      <label>横坐标 X<input type="number" required min="0" max="4294967295" v-model="t.x"></label>
      <label>纵坐标 Y<input type="number" required min="0" max="4294967295" v-model="t.y"></label>
    </div>
    <label v-if="t.kind==='color'">目标颜色 · {{ t.hex }}<input type="color" v-model="t.hex"></label>
    <label v-if="'path' in t">{{ t.kind==='yolo' ? '检测模型' : '模板图片' }}
      <div class="line">
        <input required pattern=".*\S.*" v-model="t.path" :title="t.path" :placeholder="t.kind==='yolo'?'选择 .onnx 文件':'选择 PNG 或 JPEG'">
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
      <button type="button" v-if="t.kind==='template'" class="tonal" @click="inspect(true)" :disabled="busy||!display">
        <Crop/>框选模板
      </button>
      <button type="button" class="outline" @click="inspect(false)" :disabled="busy||!display"><ScanSearch/>{{busy?'读取中…':'试检测'}}</button>
    </div>
    <label class="line"><input type="checkbox" v-model="waitForSwitch">留 3 秒切换窗口再截图</label>
    <small>{{countdown ? countdown+' 秒后截图，请切换到目标窗口' : '仅截取画面，不执行动作。'}}</small>
    <Teleport to="body">
    <dialog ref="modal" @close="clearPreview" @cancel="busy && $event.preventDefault()">
      <template v-if="frame">
        <div class="line wrap">
          <b v-if="cropping">拖动框选模板</b>
          <b v-else-if="picking">点击画面{{t.kind==='point'?'选择位置':'提取颜色'}}</b>
          <b v-else-if="frame.hit">已命中 ({{frame.hit.x}}, {{frame.hit.y}}) {{ t.kind==='yolo'?Math.round(frame.hit.score*100)+'%':'' }}</b>
          <b v-else>未找到目标</b>
          <small>{{box?'选区 ':''}}{{box?.width ?? frame.width}} × {{box?.height ?? frame.height}}</small><div class="spacer"></div>
          <button v-if="cropping" type="button" class="primary" :disabled="!box || drag || busy" @click="saveCrop">{{busy?'保存中…':'保存模板'}}</button>
          <slot/>
          <button type="button" class="icon" title="关闭" :disabled="busy" @click="modal.close()"><X/></button>
        </div>
        <small v-if="cropping">仅保存选区为 PNG，位于 Waytok 数据目录的 templates 文件夹。删除任务会保留图片。</small>
        <div v-if="cropError" class="warning" role="alert">{{cropError}}</div>
        <div v-if="frame.targets?.length" class="targets line wrap">
          <small v-for="target in frame.targets" :key="target.step" :class="{warning: !target.position}">
            第 {{target.step}} 步 · {{target.position ? '('+target.position.join(', ')+')' : '偏移超出画面'}}
          </small>
        </div>
        <div class="shot" :class="{cropping}">
          <img ref="photo" :src="frame.url" alt="会话截图" @click="choose" :class="{pick:picking}" draggable="false"
            @pointerdown="startCrop" @pointermove="updateCrop" @pointerup="updateCrop"
            @pointercancel="cancelCrop" @lostpointercapture="cancelCrop">
          <div v-if="box" class="selection" :style="selection"></div>
          <i v-if="frame.hit" :style="marker(frame.hit.x,frame.hit.y)"></i>
          <template v-for="target in frame.targets" :key="target.step">
            <i v-if="target.position" class="target" :style="marker(...target.position)">{{target.step}}</i>
          </template>
        </div>
      </template>
    </dialog>
    </Teleport>
  </section>
</template>
