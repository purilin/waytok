<script setup>
import { computed, nextTick, ref, watch } from 'vue'
import { open } from '@tauri-apps/plugin-dialog'
import {
  Crosshair,
  Pipette,
  Image,
  ScanFace,
  FolderOpen,
  Crop,
  Focus,
  ScanSearch,
  X,
  FileImage,
  Cpu,
} from 'lucide-vue-next'
import { trigger, triggers, templateModes } from './tasks'
import { useSlidingIndicator } from './motion'

const t = defineModel({ required: true })

const props = defineProps({
  display: { type: String, default: '' },
  disabled: { type: Boolean, default: false },
  compact: { type: Boolean, default: false },
})

const emit = defineEmits(['error', 'open-preview'])

const icons = {
  color: Pipette,
  template: Image,
  yolo: ScanFace,
}

const REGION_KINDS = new Set(['color', 'template', 'yolo'])
const THRESHOLD_PRESETS = [75, 85, 95]
const YOLO_SIZES = [320, 640, 1280]

const supportsRegion = computed(() => REGION_KINDS.has(t.value?.kind))

const fileBasename = computed(() => {
  const p = t.value?.path
  if (!p || typeof p !== 'string') return ''
  const parts = p.trim().split(/[\\/]/)
  return parts[parts.length - 1] || p.trim()
})

const tolerancePercent = computed(() => {
  const tol = Number(t.value?.tolerance ?? 10)
  return Math.max(0, Math.min(100, Math.round((tol / 80) * 100)))
})

const thresholdPercent = computed(() => {
  const th = Number(t.value?.threshold ?? 85)
  return Math.max(0, Math.min(100, Math.round(((th - 50) / 50) * 100)))
})

const confidencePercent = computed(() => {
  const conf = Number(t.value?.confidence ?? 60)
  return Math.max(0, Math.min(100, Math.round(((conf - 1) / 99) * 100)))
})

const templateModeRef = ref(null)
const {
  indicatorStyle: templateModeStyle,
  sync: syncTemplateMode,
} = useSlidingIndicator(templateModeRef, 'button.active', 'x')

watch(
  [() => t.value?.kind, () => t.value?.mode],
  () => {
    nextTick(() => syncTemplateMode())
  },
  { flush: 'post' },
)

function switchKind(kind) {
  if (!t.value || t.value.kind === kind || props.disabled) return
  const next = trigger(kind)
  if (REGION_KINDS.has(kind) && t.value.region) {
    next.region = { ...t.value.region }
  }
  t.value = next
}

async function browse() {
  if (props.disabled) return
  const isYolo = t.value.kind === 'yolo'
  try {
    const file = await open({
      filters: [
        {
          name: isYolo ? 'ONNX 模型' : '图片',
          extensions: isYolo ? ['onnx'] : ['png', 'jpg', 'jpeg', 'webp', 'bmp'],
        },
      ],
    })
    if (file) {
      t.value.path = Array.isArray(file) ? file[0] : file
    }
  } catch (err) {
    emit('error', err)
  }
}

function clearRegion() {
  if (props.disabled || !supportsRegion.value) return
  t.value.region = null
}

function openPreview(mode) {
  emit('open-preview', { mode })
}
</script>

<template>
  <div class="trigger-fields" :class="{ compact }">
    <div class="tiles">
      <button
        v-for="(label, kind) in triggers"
        :key="kind"
        v-ripple
        type="button"
        class="trigger-tile"
        :class="[`kind-${kind}`, { chosen: t.kind === kind }]"
        :disabled="disabled"
        @click="switchKind(kind)"
      >
        <span class="trigger-tile-icon" aria-hidden="true">
          <component :is="icons[kind]" />
        </span>
        <span>{{ label }}</span>
      </button>
    </div>

    <Transition name="md-panel-fade" mode="out-in">
      <small v-if="t.kind === 'always'">流程块需要检测条件，请选择颜色、图片模板或 YOLO。</small>
      <div v-else-if="t.kind === 'point'" key="point" class="trigger-kind-panel">
        <small>旧版固定位置触发器仍可使用。新流程请在鼠标步骤中选择「指定坐标」。</small>
        <div class="trigger-readout-strip">
          <span class="readout-pill mono">
            <Crosshair class="mini-icon" />({{ t.x ?? 0 }}, {{ t.y ?? 0 }})
          </span>
          <div class="spacer"></div>
          <button
            v-ripple
            type="button"
            class="tonal sm"
            :disabled="disabled"
            @click="openPreview('pick')"
          >
            <Crosshair />画面选点
          </button>
          <button
            v-ripple
            type="button"
            class="outline sm"
            :disabled="disabled"
            @click="openPreview('detect')"
          >
            <ScanSearch />预览检测
          </button>
        </div>
        <div class="row">
          <label>
            横坐标 X
            <input
              type="number"
              required
              min="0"
              max="4294967295"
              class="mono"
              v-model.number="t.x"
              :disabled="disabled"
            />
          </label>
          <label>
            纵坐标 Y
            <input
              type="number"
              required
              min="0"
              max="4294967295"
              class="mono"
              v-model.number="t.y"
              :disabled="disabled"
            />
          </label>
        </div>
      </div>

      <div v-else-if="t.kind === 'color'" key="color" class="trigger-kind-panel">
        <div class="color-hero-card">
          <label class="color-swatch-well" title="点击选择目标颜色">
            <span class="color-swatch-preview" :style="{ backgroundColor: t.hex || '#1c8063' }"></span>
            <input type="color" v-model="t.hex" :disabled="disabled" aria-label="拾取颜色" />
          </label>
          <div class="color-hero-meta">
            <span class="color-hero-label">目标颜色</span>
            <input
              type="text"
              required
              pattern="#[0-9a-fA-F]{6}"
              maxlength="7"
              class="mono color-hex-input"
              v-model="t.hex"
              :disabled="disabled"
              aria-label="十六进制颜色值"
            />
          </div>
          <button
            v-ripple
            type="button"
            class="tonal sm"
            :disabled="disabled"
            @click="openPreview('pick')"
          >
            <Pipette />画面取色
          </button>
        </div>

        <div class="gauge-field">
          <div class="gauge-head">
            <span>颜色容差</span>
            <span class="mono gauge-val">±{{ t.tolerance }}</span>
          </div>
          <input
            type="range"
            min="0"
            max="80"
            class="md-slider is-secondary"
            :style="{ '--val-pct': `${tolerancePercent}%` }"
            v-model.number="t.tolerance"
            :disabled="disabled"
            aria-label="颜色容差"
          />
        </div>
      </div>

      <div v-else-if="t.kind === 'template'" key="template" class="trigger-kind-panel">
        <div v-if="fileBasename" class="trigger-readout-strip">
          <span class="readout-pill" :title="t.path">
            <FileImage class="mini-icon" />
            <span class="readout-file mono">{{ fileBasename }}</span>
          </span>
          <span class="readout-pill is-accent mono">{{ t.threshold ?? 85 }}%</span>
          <div class="spacer"></div>
          <button
            v-ripple
            type="button"
            class="tonal sm"
            :disabled="disabled"
            @click="openPreview('crop')"
          >
            <Crop />框选模板
          </button>
        </div>

        <label>
          模板图片
          <div class="line">
            <input
              required
              pattern=".*\S.*"
              v-model="t.path"
              :title="t.path"
              placeholder="选择 PNG / JPEG / WebP 或在画面框选"
              :disabled="disabled"
            />
            <button
              v-ripple.center
              type="button"
              class="icon"
              title="选择图片文件"
              :disabled="disabled"
              @click="browse"
            >
              <FolderOpen />
            </button>
          </div>
        </label>

        <div class="line wrap">
          <div
            ref="templateModeRef"
            class="mode-segment template-mode-seg has-indicator"
            role="group"
            aria-label="匹配模式"
          >
            <span
              class="md-seg-indicator is-primary"
              :style="templateModeStyle"
              aria-hidden="true"
            />
            <button
              v-for="(label, modeKey) in templateModes"
              :key="modeKey"
              v-ripple
              type="button"
              :class="{ active: (t.mode || 'auto') === modeKey }"
              :disabled="disabled"
              @click="t.mode = modeKey"
            >
              {{ label }}
            </button>
          </div>
          <button
            v-if="!fileBasename"
            v-ripple
            type="button"
            class="tonal sm"
            :disabled="disabled"
            @click="openPreview('crop')"
          >
            <Crop />框选模板
          </button>
        </div>

        <div class="row">
          <div class="gauge-field">
            <div class="gauge-head">
              <span>最低相似度</span>
              <div class="quick-mini-chips" role="group" aria-label="相似度预设">
                <button
                  v-for="p in THRESHOLD_PRESETS"
                  :key="p"
                  v-ripple
                  type="button"
                  class="mini-chip mono"
                  :class="{ active: (t.threshold ?? 85) === p }"
                  :disabled="disabled"
                  @click="t.threshold = p"
                >
                  {{ p }}%
                </button>
              </div>
            </div>
            <input
              type="range"
              min="50"
              max="100"
              class="md-slider"
              :style="{ '--val-pct': `${thresholdPercent}%` }"
              v-model.number="t.threshold"
              :disabled="disabled"
              aria-label="最低相似度"
            />
          </div>

          <div class="gauge-field">
            <div class="gauge-head">
              <span>颜色容差</span>
              <span class="mono gauge-val">±{{ t.tolerance ?? 12 }}</span>
            </div>
            <input
              type="range"
              min="0"
              max="80"
              class="md-slider is-secondary"
              :style="{ '--val-pct': `${tolerancePercent}%` }"
              v-model.number="t.tolerance"
              :disabled="disabled"
              aria-label="颜色容差"
            />
          </div>
        </div>
      </div>

      <div v-else-if="t.kind === 'yolo'" key="yolo" class="trigger-kind-panel">
        <div v-if="fileBasename" class="trigger-readout-strip">
          <span class="readout-pill" :title="t.path">
            <Cpu class="mini-icon" />
            <span class="readout-file mono">{{ fileBasename }}</span>
          </span>
          <span class="readout-pill is-accent mono">{{ t.size }}px</span>
        </div>

        <label>
          检测模型
          <div class="line">
            <input
              required
              pattern=".*\S.*"
              v-model="t.path"
              :title="t.path"
              placeholder="选择 .onnx 模型文件"
              :disabled="disabled"
            />
            <button
              v-ripple.center
              type="button"
              class="icon"
              title="选择 ONNX 文件"
              :disabled="disabled"
              @click="browse"
            >
              <FolderOpen />
            </button>
          </div>
        </label>

        <div class="gauge-field">
          <div class="gauge-head">
            <span>最低置信度</span>
            <span class="mono gauge-val">{{ t.confidence }}%</span>
          </div>
          <input
            type="range"
            min="1"
            max="100"
            class="md-slider is-tertiary"
            :style="{ '--val-pct': `${confidencePercent}%` }"
            v-model.number="t.confidence"
            :disabled="disabled"
            aria-label="最低置信度"
          />
        </div>

        <details>
          <summary>模型选项 · 输入 {{ t.size }}px</summary>
          <div class="row">
            <label>
              类别编号
              <input
                type="number"
                min="0"
                placeholder="全部"
                class="mono"
                :value="t.class"
                :disabled="disabled"
                @input="t.class = $event.target.value === '' ? null : $event.target.valueAsNumber"
              />
            </label>
            <label>
              输入边长
              <input
                type="number"
                min="160"
                max="1536"
                required
                class="mono"
                v-model.number="t.size"
                :disabled="disabled"
              />
            </label>
          </div>
          <div class="quick-mini-chips" style="margin-top: 8px;" role="group" aria-label="输入尺寸预设">
            <button
              v-for="sz in YOLO_SIZES"
              :key="sz"
              v-ripple
              type="button"
              class="mini-chip mono"
              :class="{ active: t.size === sz }"
              :disabled="disabled"
              @click="t.size = sz"
            >
              {{ sz }}
            </button>
          </div>
        </details>
      </div>
    </Transition>

    <div v-if="supportsRegion" class="roi-bar">
      <span class="roi-badge" :class="{ active: !!t.region }">
        <Focus />
        <template v-if="t.region">
          <span class="mono">
            检测区域: ({{ t.region.x }}, {{ t.region.y }}) {{ t.region.width }}×{{ t.region.height }}
          </span>
          <button
            v-ripple.center
            type="button"
            class="roi-clear"
            title="清除检测区域，恢复全屏检测"
            :disabled="disabled"
            @click="clearRegion"
          >
            <X />
          </button>
        </template>
        <template v-else>全屏检测</template>
      </span>
      <div class="spacer"></div>
      <button
        v-ripple
        type="button"
        class="tonal-secondary sm"
        :disabled="disabled"
        @click="openPreview('roi')"
      >
        <Focus />框选检测区域
      </button>
      <button
        v-ripple
        type="button"
        class="outline sm"
        :disabled="disabled"
        @click="openPreview('detect')"
      >
        <ScanSearch />预览检测
      </button>
    </div>
  </div>
</template>

<style scoped>
.trigger-fields .tiles {
  grid-template-columns: repeat(auto-fit, minmax(min(100%, 108px), 1fr));
}
</style>
