<script setup>
import { computed, nextTick, onMounted, onUnmounted, ref, watch } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { open } from '@tauri-apps/plugin-dialog'
import {
  Camera,
  ImagePlus,
  ScanSearch,
  Focus,
  Crop,
  Crosshair,
  RefreshCw,
  Check,
  X,
  Palette,
  Sparkles,
  Square,
  SlidersHorizontal,
  Timer,
} from 'lucide-vue-next'
import {
  collectTriggers,
  templateModes,
  triggers,
  pixel,
  cropEdge,
  cropBox,
  clampRegion,
} from './tasks'
import { useSlidingIndicator } from './motion'

const props = defineProps({
  task: { type: Object, required: true },
  display: { type: String, default: '' },
  selectedTriggerId: { type: String, default: '' },
  initialMode: { type: String, default: 'detect' },
  busy: { type: Boolean, default: false },
  dynamicFromPreview: { type: Boolean, default: false },
  running: { type: Boolean, default: false },
  runningName: { type: String, default: '' },
})

const emit = defineEmits([
  'update:selectedTriggerId',
  'busy',
  'error',
  'notice',
  'palette-extracted',
  'stop',
])

const frame = defineModel('frame', { default: null })
const mode = ref(props.initialMode || 'detect')
const photo = ref(null)
const sourceImagePath = ref('')
const detecting = ref(false)
const waitForSwitch = ref(false)
const countdown = ref(0)
const autoRefresh = ref(false)

const hover = ref(null)
const drag = ref(null)
const draftBox = ref(null)
const cropError = ref('')

let autoTimer = null
let debounceTimer = null
let sampleCanvas = null
let sampleCtx = null

const triggerEntries = computed(() => collectTriggers(props.task))

const activeEntry = computed(() => {
  if (!triggerEntries.value.length) return null
  return (
    triggerEntries.value.find((entry) => entry.id === props.selectedTriggerId) ||
    triggerEntries.value[0]
  )
})

const activeTrigger = computed(() => activeEntry.value?.trigger || null)

const canRoi = computed(() =>
  ['color', 'template', 'yolo'].includes(activeTrigger.value?.kind),
)
const canCrop = computed(() => activeTrigger.value?.kind === 'template')
const canPick = computed(() => ['point', 'color'].includes(activeTrigger.value?.kind))

const previewTabsRef = ref(null)
const {
  indicatorStyle: previewTabsStyle,
  sync: syncPreviewTabs,
} = useSlidingIndicator(previewTabsRef, 'button.active', 'x')

const quickModeRef = ref(null)
const {
  indicatorStyle: quickModeStyle,
  sync: syncQuickMode,
} = useSlidingIndicator(quickModeRef, 'button.active', 'x')

watch(
  [mode, canRoi, canCrop, canPick],
  () => {
    nextTick(() => syncPreviewTabs())
  },
  { flush: 'post' },
)

watch(
  [() => activeTrigger.value?.kind, () => activeTrigger.value?.mode],
  () => {
    nextTick(() => syncQuickMode())
  },
  { flush: 'post' },
)

function sliderPct(val, min, max) {
  const n = Number(val ?? min)
  const pct = Math.max(0, Math.min(100, Math.round(((n - min) / (max - min)) * 100)))
  return `${pct}%`
}

watch(
  () => props.initialMode,
  (nextMode) => {
    if (nextMode) setMode(nextMode)
  },
)

watch(
  activeEntry,
  (entry) => {
    const nextId = entry?.id || ''
    if (nextId !== props.selectedTriggerId) {
      emit('update:selectedTriggerId', nextId)
    }
    clearTimeout(debounceTimer)
    normalizeModeForTrigger()
  },
  { immediate: true },
)

watch(
  () => activeTrigger.value?.kind,
  () => {
    clearTimeout(debounceTimer)
    normalizeModeForTrigger()
  },
)

// Debounced live re-detect when tuning trigger parameters on a cached frame
watch(
  () => {
    const t = activeTrigger.value
    if (!t) return null
    return [t.threshold, t.tolerance, t.mode, t.confidence, t.hex, t.x, t.y]
  },
  (next, prev) => {
    if (!next || !prev) return
    if (!frame.value || drag.value || mode.value === 'crop') return
    if (!canDetectTrigger(activeTrigger.value)) return
    const changed = next.some((v, idx) => v !== prev[idx])
    if (!changed) return

    clearTimeout(debounceTimer)
    debounceTimer = setTimeout(() => {
      if (!frame.value || detecting.value || drag.value) return
      if (!canDetectTrigger(activeTrigger.value)) return
      runInspect({ reuseFrame: true, skipTrigger: false, silent: true })
    }, 220)
  },
)

watch(frame, (val) => {
  if (!val) {
    sourceImagePath.value = ''
    draftBox.value = null
  }
})

watch(
  () => props.running,
  (isRunning) => {
    if (isRunning && autoRefresh.value) {
      autoRefresh.value = false
    }
  },
)

watch(autoRefresh, (enabled) => {
  clearInterval(autoTimer)
  autoTimer = null
  if (!enabled) return
  autoTimer = setInterval(() => {
    if (detecting.value || drag.value || props.running || !props.display) return
    runInspect({ reuseFrame: false, silent: true })
  }, 1500)
})

function onWindowKeydown(e) {
  if (e.key === 'Escape' && mode.value !== 'detect') {
    e.stopPropagation()
    setMode('detect')
  }
}

onMounted(() => {
  window.addEventListener('keydown', onWindowKeydown, true)
})

onUnmounted(() => {
  clearInterval(autoTimer)
  clearTimeout(debounceTimer)
  autoTimer = null
  debounceTimer = null
  window.removeEventListener('keydown', onWindowKeydown, true)
})

function normalizeModeForTrigger() {
  if (mode.value === 'roi' && !canRoi.value) mode.value = 'detect'
  if (mode.value === 'crop' && !canCrop.value) mode.value = 'detect'
  if (mode.value === 'pick' && !canPick.value) mode.value = 'detect'
  if (mode.value !== 'crop') {
    draftBox.value = null
    cropError.value = ''
  }
}

function setMode(nextMode) {
  if (nextMode === 'roi' && !canRoi.value) {
    mode.value = 'detect'
    return
  }
  if (nextMode === 'crop' && !canCrop.value) {
    mode.value = 'detect'
    return
  }
  if (nextMode === 'pick' && !canPick.value) {
    mode.value = 'detect'
    return
  }
  mode.value = nextMode
  draftBox.value = null
  cropError.value = ''
}

function canDetectTrigger(trig) {
  if (!trig || trig.kind === 'always') return false
  if (trig.kind === 'template' || trig.kind === 'yolo') {
    return typeof trig.path === 'string' && trig.path.trim().length > 0
  }
  return true
}

function buildOffsets() {
  const raw = activeEntry.value?.mouseOffsets || []
  const offsets = []
  for (const item of raw) {
    const dx = Number(item.dx ?? 0)
    const dy = Number(item.dy ?? 0)
    if (
      Number.isInteger(dx) &&
      Number.isInteger(dy) &&
      dx >= -2147483648 &&
      dx <= 2147483647 &&
      dy >= -2147483648 &&
      dy <= 2147483647
    ) {
      offsets.push({ step: item.step, dx, dy })
    }
  }
  return offsets
}

async function runInspect({
  reuseFrame = false,
  imagePath = null,
  skipTrigger = false,
  silent = false,
} = {}) {
  clearTimeout(debounceTimer)
  if (detecting.value) return
  if (!reuseFrame && !imagePath && !props.display) {
    emit('error', '请先选择可用的目标会话，或打开本地图片测试')
    return
  }

  const trig = activeTrigger.value
  const shouldDetect = !skipTrigger && canDetectTrigger(trig)
  const offsets = shouldDetect ? buildOffsets() : []

  detecting.value = true
  emit('busy', true)
  try {
    if (!reuseFrame && !imagePath && waitForSwitch.value && !silent) {
      for (countdown.value = 3; countdown.value > 0; countdown.value--) {
        await new Promise((resolve) => setTimeout(resolve, 1000))
      }
    }

    const payload = {
      display: props.display || '',
      trigger: shouldDetect ? trig : null,
      offsets,
    }
    if (reuseFrame) payload.reuseFrame = true
    if (imagePath) payload.imagePath = imagePath

    const result = await invoke('inspect', payload)
    frame.value = result
    cropError.value = ''

    if (!shouldDetect && trig && !skipTrigger && !silent && (trig.kind === 'template' || trig.kind === 'yolo')) {
      emit('notice', trig.kind === 'template' ? '已截取画面，可直接拖动框选模板图片' : '已截取画面，选择 ONNX 模型后即可检测')
    }

    if (props.dynamicFromPreview && result?.palette?.length) {
      await nextTick()
      emit('palette-extracted', { palette: result.palette, imageEl: photo.value })
    }
  } catch (err) {
    if (autoRefresh.value) autoRefresh.value = false
    if (!silent) emit('error', err)
  } finally {
    countdown.value = 0
    detecting.value = false
    emit('busy', false)
  }
}

async function captureLive() {
  sourceImagePath.value = ''
  const skipTrigger = mode.value === 'crop' || mode.value === 'pick'
  await runInspect({ reuseFrame: false, skipTrigger })
}

async function openLocalImage() {
  if (detecting.value) return
  try {
    const file = await open({
      filters: [{ name: '图片', extensions: ['png', 'jpg', 'jpeg', 'webp', 'bmp'] }],
    })
    if (!file) return
    const path = Array.isArray(file) ? file[0] : file
    sourceImagePath.value = path
    autoRefresh.value = false
    await runInspect({ imagePath: path, skipTrigger: mode.value === 'crop' || mode.value === 'pick' })
  } catch (err) {
    emit('error', err)
  }
}

async function detectCurrent() {
  if (!frame.value) return
  if (mode.value === 'crop') {
    mode.value = 'detect'
    draftBox.value = null
  }
  await runInspect({ reuseFrame: true, skipTrigger: false })
}

async function captureForMode(targetMode) {
  setMode(targetMode || 'detect')
  if (!frame.value && props.display) {
    await runInspect({
      reuseFrame: false,
      skipTrigger: targetMode === 'crop' || targetMode === 'pick',
    })
  } else if (frame.value && targetMode === 'detect' && canDetectTrigger(activeTrigger.value)) {
    await runInspect({ reuseFrame: true, skipTrigger: false })
  }
}

function sampleHexAt(x, y) {
  const img = photo.value
  if (!img || !img.complete || !img.naturalWidth) return null
  try {
    if (!sampleCanvas) {
      sampleCanvas = document.createElement('canvas')
      sampleCanvas.width = 1
      sampleCanvas.height = 1
      sampleCtx = sampleCanvas.getContext('2d', { willReadFrequently: true })
    }
    if (!sampleCtx) return null
    sampleCtx.drawImage(img, x, y, 1, 1, 0, 0, 1, 1)
    const [r, g, b] = sampleCtx.getImageData(0, 0, 1, 1).data
    return (
      '#' +
      [r, g, b]
        .map((c) => c.toString(16).padStart(2, '0'))
        .join('')
    )
  } catch {
    return null
  }
}

function onPointerDown(e) {
  if (!frame.value || detecting.value || drag.value || e.button !== 0) return
  if (mode.value !== 'roi' && mode.value !== 'crop') return
  if (mode.value === 'roi' && !canRoi.value) return
  if (mode.value === 'crop' && !canCrop.value) return

  if (e.isTrusted) {
    try {
      e.currentTarget.setPointerCapture(e.pointerId)
    } catch {
      // Ignore synthetic events without active pointer capture
    }
  }
  drag.value = {
    id: e.pointerId,
    kind: mode.value,
    start: cropEdge(e, frame.value),
  }
  draftBox.value = null
  cropError.value = ''
}

function onPointerMove(e) {
  if (!frame.value) return
  const pt = pixel(e, frame.value)
  hover.value = {
    x: pt.x,
    y: pt.y,
    hex: sampleHexAt(pt.x, pt.y),
  }

  if (drag.value?.id === e.pointerId) {
    draftBox.value = cropBox(drag.value.start, cropEdge(e, frame.value))
  }
}

async function onPointerUp(e) {
  if (!frame.value || drag.value?.id !== e.pointerId) return
  const kind = drag.value.kind
  const rawBox = cropBox(drag.value.start, cropEdge(e, frame.value))
  drag.value = null

  const clamped = clampRegion(rawBox, frame.value)
  if (kind === 'roi') {
    draftBox.value = null
    if (clamped && activeTrigger.value) {
      activeTrigger.value.region = clamped
      emit('notice', `已设置检测区域 (${clamped.x}, ${clamped.y}) ${clamped.width}×${clamped.height}`)
      mode.value = 'detect'
      await runInspect({ reuseFrame: true, skipTrigger: false })
    }
  } else if (kind === 'crop') {
    draftBox.value = clamped
  }
}

function onPointerCancel(e) {
  if (drag.value?.id === e.pointerId) {
    drag.value = null
    draftBox.value = null
  }
}

function onPointerLeave() {
  if (!drag.value) hover.value = null
}

async function onImageClick(e) {
  if (mode.value !== 'pick' || !canPick.value || !frame.value || !activeTrigger.value || detecting.value) {
    return
  }
  const { x, y } = pixel(e, frame.value)
  if (activeTrigger.value.kind === 'point') {
    activeTrigger.value.x = x
    activeTrigger.value.y = y
    emit('notice', `已选择坐标 (${x}, ${y})`)
  } else if (activeTrigger.value.kind === 'color') {
    const hex = sampleHexAt(x, y)
    if (!hex) {
      emit('error', '无法读取当前像素颜色')
      return
    }
    activeTrigger.value.hex = hex
    emit('notice', `已提取目标颜色 ${hex}`)
  }
  mode.value = 'detect'
  await runInspect({ reuseFrame: true, skipTrigger: false })
}

async function saveCrop() {
  if (!draftBox.value || !frame.value || detecting.value || drag.value || !activeTrigger.value) return
  const region = clampRegion(draftBox.value, frame.value)
  if (!region) return

  detecting.value = true
  emit('busy', true)
  cropError.value = ''
  try {
    let savedPath = null
    try {
      savedPath = await invoke('crop_cached_frame', { region })
    } catch {
      const { x, y, width, height } = region
      const canvas = document.createElement('canvas')
      canvas.width = width
      canvas.height = height
      const ctx = canvas.getContext('2d')
      ctx.drawImage(photo.value, x, y, width, height, 0, 0, width, height)
      const blob = await new Promise((resolve) => canvas.toBlob(resolve, 'image/png'))
      if (!blob) throw new Error('图片编码失败，请缩小选区')
      savedPath = await invoke('save_template', new Uint8Array(await blob.arrayBuffer()))
    }

    activeTrigger.value.path = savedPath
    draftBox.value = null
    mode.value = 'detect'
    emit('notice', '模板已保存并自动绑定')
  } catch (err) {
    cropError.value = String(err)
    emit('error', err)
    return
  } finally {
    detecting.value = false
    emit('busy', false)
  }

  await runInspect({ reuseFrame: true, skipTrigger: false })
}

function cancelCropDraft() {
  draftBox.value = null
  cropError.value = ''
}

function clearRegion() {
  if (!activeTrigger.value || !canRoi.value) return
  activeTrigger.value.region = null
  if (frame.value && canDetectTrigger(activeTrigger.value)) {
    runInspect({ reuseFrame: true, skipTrigger: false })
  }
}

function boxStyle(box) {
  if (!box || !frame.value) return {}
  return {
    left: `${(box.x / frame.value.width) * 100}%`,
    top: `${(box.y / frame.value.height) * 100}%`,
    width: `${(box.width / frame.value.width) * 100}%`,
    height: `${(box.height / frame.value.height) * 100}%`,
  }
}

function markerStyle(x, y) {
  if (!frame.value) return {}
  return {
    left: `${((x + 0.5) / frame.value.width) * 100}%`,
    top: `${((y + 0.5) / frame.value.height) * 100}%`,
  }
}

const activeRoiDisplay = computed(() => {
  if (drag.value?.kind === 'roi' && draftBox.value) {
    return clampRegion(draftBox.value, frame.value)
  }
  return activeTrigger.value?.region || null
})

const secondaryHits = computed(() => {
  const hits = frame.value?.hits || []
  if (hits.length <= 1) return []
  const main = frame.value?.hit
  return hits.filter(
    (h) =>
      h.bbox &&
      (!main || h.x !== main.x || h.y !== main.y || h.score !== main.score),
  )
})

const displayScore = computed(() => {
  const score = frame.value?.hit?.score ?? frame.value?.best?.score
  if (typeof score !== 'number' || Number.isNaN(score)) return null
  return Math.max(0, Math.min(100, Math.round(score * 100)))
})

const sourceLabel = computed(() => {
  if (!sourceImagePath.value) return props.display || '实时会话'
  const parts = sourceImagePath.value.split('/')
  return `本地图片 · ${parts[parts.length - 1]}`
})

const modeHint = computed(() => {
  if (mode.value === 'roi') return '在画面上拖动框选检测区域，松手后立即生效并重新检测（Esc 取消）'
  if (mode.value === 'crop') return '在画面上拖动框选模板图片，松手后点击保存（Esc 取消）'
  if (mode.value === 'pick') {
    return activeTrigger.value?.kind === 'color'
      ? '点击画面任意像素提取目标颜色（Esc 取消）'
      : '点击画面任意位置设置固定坐标（Esc 取消）'
  }
  return '调整下方参数会自动实时复检当前画面，或随时切换画布工具标定'
})

function applyPalette(palette) {
  emit('palette-extracted', { palette, imageEl: photo.value })
}

function onTriggerChange(event) {
  emit('update:selectedTriggerId', event.target.value)
  nextTick(() => {
    if (frame.value && canDetectTrigger(activeTrigger.value)) {
      runInspect({ reuseFrame: true, skipTrigger: false })
    }
  })
}

defineExpose({
  captureLive,
  captureForMode,
  detectCurrent,
  setMode,
  hasFrame: () => Boolean(frame.value),
})
</script>

<template>
  <div class="preview-workspace">
    <!-- Left / Main Interactive Canvas Stage -->
    <div class="preview-stage">
      <div class="preview-toolbar">
        <div
          ref="previewTabsRef"
          class="view-tabs preview-mode-tabs has-indicator"
          role="group"
          aria-label="画布工具"
        >
          <span class="md-seg-indicator" :style="previewTabsStyle" aria-hidden="true" />
          <button
            v-ripple
            type="button"
            :class="{ active: mode === 'detect' }"
            :disabled="detecting"
            @click="setMode('detect')"
          >
            <ScanSearch />查看与检测
          </button>
          <button
            v-ripple
            type="button"
            :class="{ active: mode === 'roi' }"
            :disabled="detecting || !canRoi"
            @click="setMode('roi')"
          >
            <Focus />框选检测区域
          </button>
          <button
            v-ripple
            type="button"
            :class="{ active: mode === 'crop' }"
            :disabled="detecting || !canCrop"
            @click="setMode('crop')"
          >
            <Crop />框选模板
          </button>
          <button
            v-ripple
            type="button"
            :class="{ active: mode === 'pick' }"
            :disabled="detecting || !canPick"
            @click="setMode('pick')"
          >
            <Crosshair />选点/取色
          </button>
        </div>

        <div class="spacer"></div>

        <button
          v-ripple
          type="button"
          class="primary"
          :disabled="detecting || !display"
          @click="captureLive"
        >
          <Camera />{{ countdown ? `${countdown}s…` : detecting ? '读取中…' : '截取画面' }}
        </button>

        <button
          v-ripple
          type="button"
          class="delay-chip-btn"
          :class="waitForSwitch ? 'tonal' : 'outline'"
          :aria-pressed="waitForSwitch"
          :disabled="detecting"
          title="截图前倒计时 3 秒，方便切到目标应用窗口"
          @click="waitForSwitch = !waitForSwitch"
        >
          <Timer class="mini-icon" />留 3 秒切换窗口
        </button>

        <button
          v-ripple
          type="button"
          class="tonal-secondary"
          :disabled="detecting"
          @click="openLocalImage"
        >
          <ImagePlus />打开本地图片
        </button>
        <button
          v-ripple
          type="button"
          class="outline"
          :disabled="detecting || !frame || !activeTrigger"
          @click="detectCurrent"
        >
          <ScanSearch />检测当前画面
        </button>
        <button
          v-ripple
          type="button"
          :class="autoRefresh ? 'tonal' : 'outline'"
          :disabled="!display || running"
          :title="autoRefresh ? '停止每 1.5 秒自动刷新' : '每 1.5 秒自动截取并检测'"
          @click="autoRefresh = !autoRefresh"
        >
          <RefreshCw :class="{ spin: autoRefresh }" />{{ autoRefresh ? '自动刷新中' : '自动刷新' }}
        </button>
        <button
          v-if="running"
          v-ripple
          type="button"
          class="danger"
          :title="'停止「' + runningName + '」'"
          @click="$emit('stop')"
        >
          <Square />停止运行
        </button>
      </div>

      <Transition name="md-panel-fade">
        <div v-if="countdown" class="countdown-banner" role="status">
          <Timer class="mini-icon" />{{ countdown }} 秒后截取画面，请立即切换到目标窗口…
        </div>
      </Transition>

      <div class="preview-canvas-wrap">
        <Transition name="md-fade-only" mode="out-in">
          <div v-if="!frame" key="empty" class="preview-empty">
            <ScanSearch />
            <strong>实时检测与画布标定</strong>
            <small>截取当前 Wayland 会话画面，或打开本地原始图片测试模板与区域匹配。</small>
            <div class="line wrap" style="justify-content: center; margin-top: 6px;">
              <button
                v-ripple
                type="button"
                class="primary"
                :disabled="detecting || !display"
                @click="captureLive"
              >
                <Camera />截取当前会话画面
              </button>
              <button
                v-ripple
                type="button"
                class="tonal"
                :disabled="detecting"
                @click="openLocalImage"
              >
                <ImagePlus />打开本地图片测试
              </button>
            </div>
          </div>

          <div
            v-else
            key="stage"
            class="shot-stage"
            :class="{
              dragging: mode === 'roi' || mode === 'crop',
              pick: mode === 'pick',
            }"
          >
            <img
              ref="photo"
              :src="frame.url"
              alt="预览画面"
              draggable="false"
              :class="{ pick: mode === 'pick' || mode === 'roi' || mode === 'crop' }"
              @click="onImageClick"
              @pointerdown="onPointerDown"
              @pointermove="onPointerMove"
              @pointerup="onPointerUp"
              @pointercancel="onPointerCancel"
              @lostpointercapture="onPointerCancel"
              @pointerleave="onPointerLeave"
            />

            <!-- Scanning Beam -->
            <div v-if="detecting" class="scan-overlay"></div>

            <!-- Active Search ROI Overlay -->
            <div
              v-if="activeRoiDisplay && mode !== 'crop'"
              class="roi-box"
              :style="boxStyle(activeRoiDisplay)"
            >
              <span class="roi-tag">
                检测区域 {{ activeRoiDisplay.width }}×{{ activeRoiDisplay.height }}
              </span>
            </div>

            <!-- Template Crop Box -->
            <div
              v-if="mode === 'crop' && draftBox"
              class="crop-box"
              :style="boxStyle(draftBox)"
            ></div>

            <!-- Secondary Multi-Hits (YOLO etc.) -->
            <div
              v-for="(h, idx) in secondaryHits"
              :key="'sec-' + idx"
              class="hit-bbox-secondary"
              :style="boxStyle(h.bbox)"
            ></div>

            <!-- Winning Hit Bounding Box -->
            <div
              v-if="frame.hit?.bbox && mode !== 'crop'"
              :key="`hit-bbox-${frame.hit.x}-${frame.hit.y}-${frame.hit.bbox.width}`"
              class="hit-bbox"
              :style="boxStyle(frame.hit.bbox)"
            >
              <span class="hit-bbox-label">
                命中 · {{ Math.round((frame.hit.score ?? 1) * 100) }}%
              </span>
            </div>

            <!-- Winning Hit Crosshair -->
            <div
              v-if="frame.hit && mode !== 'crop'"
              :key="`hit-pt-${frame.hit.x}-${frame.hit.y}`"
              class="hit-marker"
              :style="markerStyle(frame.hit.x, frame.hit.y)"
            ></div>

            <!-- Best Candidate Diagnostic Box (when not matched) -->
            <div
              v-if="!frame.hit && frame.best?.bbox && mode !== 'crop'"
              class="best-bbox"
              :style="boxStyle(frame.best.bbox)"
            >
              <span class="best-bbox-label">
                最佳候选 {{ Math.round((frame.best.score ?? 0) * 100) }}%
              </span>
            </div>

            <!-- Offset Mouse Target Badges -->
            <template v-if="mode !== 'crop'">
              <template v-for="(target, targetIdx) in frame.targets" :key="target.step">
                <div
                  v-if="target.position"
                  class="target-marker"
                  :style="[markerStyle(target.position[0], target.position[1]), { '--marker-i': targetIdx }]"
                >
                  {{ target.step }}
                </div>
              </template>
            </template>
          </div>
        </Transition>

        <!-- Floating Crop Save Bar -->
        <Transition name="pop">
          <div v-if="mode === 'crop' && draftBox && !drag" class="crop-floating-bar">
            <span class="mono">选区 {{ draftBox.width }}×{{ draftBox.height }}</span>
            <button
              v-ripple
              type="button"
              class="primary sm"
              :disabled="detecting"
              @click="saveCrop"
            >
              <Check />保存为模板 ({{ draftBox.width }}×{{ draftBox.height }})
            </button>
            <button
              v-ripple
              type="button"
              class="outline sm"
              :disabled="detecting"
              @click="cancelCropDraft"
            >
              <X />取消
            </button>
          </div>
        </Transition>

        <!-- Floating Coordinate & Color Loupe HUD -->
        <div v-if="frame && hover" class="coord-hud">
          <span>({{ hover.x }}, {{ hover.y }})</span>
          <template v-if="hover.hex">
            <span class="coord-swatch" :style="{ backgroundColor: hover.hex }"></span>
            <span>{{ hover.hex }}</span>
          </template>
          <span class="hud-dim">{{ frame.width }}×{{ frame.height }}</span>
        </div>
        <div v-else-if="frame" class="coord-hud">
          <span>{{ sourceLabel }}</span>
          <span class="hud-dim">{{ frame.width }}×{{ frame.height }}</span>
        </div>
      </div>
    </div>

    <!-- Right / Bottom Inspector Panel -->
    <div class="preview-inspector">
      <div class="line">
        <SlidersHorizontal />
        <b>检测检查器</b>
        <div class="spacer"></div>
        <small v-if="frame" class="mono">{{ frame.width }}×{{ frame.height }}</small>
      </div>

      <small class="inspector-hint">{{ modeHint }}</small>

      <div v-if="cropError" class="warning" role="alert">{{ cropError }}</div>

      <!-- Trigger Block Switcher -->
      <label v-if="triggerEntries.length">
        当前联动触发条件
        <select :value="activeEntry?.id" @change="onTriggerChange">
          <option v-for="entry in triggerEntries" :key="entry.id" :value="entry.id">
            {{ entry.label }}
          </option>
        </select>
      </label>
      <div v-else class="inspector-metric">
        <b>暂无触发条件</b>
        <small>当前任务为纯顺序执行，可在「编辑流程」中添加条件触发块或等待触发块。</small>
      </div>

      <!-- Detection Result Card -->
      <div class="inspector-metric">
        <div class="line">
          <span
            class="branch-pill"
            :class="frame?.hit ? 'is-then' : frame && activeTrigger && canDetectTrigger(activeTrigger) ? 'is-timeout' : ''"
          >
            {{
              !frame
                ? '等待截图'
                : frame.hit
                  ? '已命中'
                  : activeTrigger && canDetectTrigger(activeTrigger)
                    ? '未命中'
                    : '仅画面'
            }}
          </span>
          <div class="spacer"></div>
          <span v-if="frame" class="mono" style="font-size: 12px;">
            {{ frame.elapsed_ms ?? 0 }} ms
          </span>
        </div>

        <div v-if="frame?.hit" class="mono" style="font-size: 13px; font-weight: 600;">
          命中坐标: ({{ frame.hit.x }}, {{ frame.hit.y }})
          <template v-if="frame.hit.bbox">
            · {{ frame.hit.bbox.width }}×{{ frame.hit.bbox.height }}
          </template>
        </div>
        <div v-else-if="frame?.best" class="mono" style="font-size: 12.5px;">
          最佳候选: ({{ frame.best.x }}, {{ frame.best.y }}) · {{ Math.round((frame.best.score ?? 0) * 100) }}%
        </div>

        <template v-if="displayScore !== null">
          <div class="line" style="font-size: 12px;">
            <span>匹配度</span>
            <div class="spacer"></div>
            <span class="mono">{{ displayScore }}%</span>
          </div>
          <div class="score-bar">
            <div
              class="score-fill"
              :class="{ 'is-miss': !frame?.hit }"
              :style="{ width: displayScore + '%' }"
            ></div>
          </div>
        </template>

        <small v-if="frame?.note">{{ frame.note }}</small>

        <div v-if="frame?.targets?.length" class="targets line wrap">
          <small
            v-for="target in frame.targets"
            :key="target.step"
            :class="{ warning: !target.position }"
          >
            第 {{ target.step }} 步 ·
            {{ target.position ? `(${target.position.join(', ')})` : '偏移超出画面' }}
          </small>
        </div>
      </div>

      <!-- Quick Parameter Tuning -->
      <div v-if="activeTrigger" class="inspector-metric">
        <div class="line">
          <b style="font-size: 13px;">快速调参 · {{ triggers[activeTrigger.kind] || activeTrigger.kind }}</b>
          <div class="spacer"></div>
          <small v-if="frame" class="live-tune-tag">实时复检</small>
        </div>

        <template v-if="activeTrigger.kind === 'template'">
          <div
            ref="quickModeRef"
            class="mode-segment has-indicator"
            role="group"
            aria-label="快速匹配模式"
          >
            <span
              class="md-seg-indicator is-primary"
              :style="quickModeStyle"
              aria-hidden="true"
            />
            <button
              v-for="(label, key) in templateModes"
              :key="key"
              v-ripple
              type="button"
              :class="{ active: (activeTrigger.mode || 'auto') === key }"
              :disabled="detecting"
              @click="activeTrigger.mode = key"
            >
              {{ label }}
            </button>
          </div>
          <label>
            最低相似度 · {{ activeTrigger.threshold ?? 85 }}%
            <input
              type="range"
              min="50"
              max="100"
              class="md-slider"
              :style="{ '--val-pct': sliderPct(activeTrigger.threshold ?? 85, 50, 100) }"
              v-model.number="activeTrigger.threshold"
              :disabled="detecting"
            />
          </label>
          <label>
            颜色容差 · ±{{ activeTrigger.tolerance ?? 12 }}
            <input
              type="range"
              min="0"
              max="80"
              class="md-slider is-secondary"
              :style="{ '--val-pct': sliderPct(activeTrigger.tolerance ?? 12, 0, 80) }"
              v-model.number="activeTrigger.tolerance"
              :disabled="detecting"
            />
          </label>
        </template>

        <template v-else-if="activeTrigger.kind === 'color'">
          <div class="color-input-wrap">
            <input type="color" v-model="activeTrigger.hex" :disabled="detecting" />
            <span class="mono">{{ activeTrigger.hex }}</span>
          </div>
          <label>
            颜色容差 · ±{{ activeTrigger.tolerance }}
            <input
              type="range"
              min="0"
              max="80"
              class="md-slider is-secondary"
              :style="{ '--val-pct': sliderPct(activeTrigger.tolerance ?? 10, 0, 80) }"
              v-model.number="activeTrigger.tolerance"
              :disabled="detecting"
            />
          </label>
        </template>

        <template v-else-if="activeTrigger.kind === 'yolo'">
          <label>
            最低置信度 · {{ activeTrigger.confidence }}%
            <input
              type="range"
              min="1"
              max="100"
              class="md-slider is-tertiary"
              :style="{ '--val-pct': sliderPct(activeTrigger.confidence ?? 60, 1, 100) }"
              v-model.number="activeTrigger.confidence"
              :disabled="detecting"
            />
          </label>
        </template>

        <template v-else-if="activeTrigger.kind === 'point'">
          <div class="row">
            <label>
              X
              <input type="number" min="0" class="mono" v-model.number="activeTrigger.x" :disabled="detecting" />
            </label>
            <label>
              Y
              <input type="number" min="0" class="mono" v-model.number="activeTrigger.y" :disabled="detecting" />
            </label>
          </div>
        </template>

        <div v-if="canRoi" class="line wrap">
          <small class="mono">
            {{
              activeTrigger.region
                ? `区域 (${activeTrigger.region.x}, ${activeTrigger.region.y}) ${activeTrigger.region.width}×${activeTrigger.region.height}`
                : '全屏检测'
            }}
          </small>
          <div class="spacer"></div>
          <button
            v-if="activeTrigger.region"
            v-ripple
            type="button"
            class="outline sm"
            :disabled="detecting"
            @click="clearRegion"
          >
            <X />清除区域
          </button>
        </div>

        <button
          v-ripple
          type="button"
          class="tonal full"
          :disabled="detecting || !frame || !canDetectTrigger(activeTrigger)"
          @click="detectCurrent"
        >
          <ScanSearch />重新检测
        </button>
      </div>

      <!-- Dynamic Palette Strip -->
      <div v-if="frame?.palette?.length" class="inspector-metric">
        <div class="line">
          <Palette />
          <b style="font-size: 13px;">画面动态色板</b>
        </div>
        <div class="palette-strip">
          <button
            v-for="hex in frame.palette"
            :key="hex"
            v-ripple.center
            type="button"
            class="palette-dot"
            :style="{ backgroundColor: hex }"
            :title="`使用 ${hex} 作为主题种子色`"
            @click="applyPalette([hex])"
          ></button>
        </div>
        <button
          v-ripple
          type="button"
          class="tonal-tertiary sm full"
          @click="applyPalette(frame.palette)"
        >
          <Sparkles />应用画面动态配色
        </button>
      </div>
    </div>
  </div>
</template>
