<script setup>
import { computed } from 'vue'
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
} from 'lucide-vue-next'
import { trigger, triggers, templateModes } from './tasks'

const t = defineModel({ required: true })

const props = defineProps({
  display: { type: String, default: '' },
  disabled: { type: Boolean, default: false },
  compact: { type: Boolean, default: false },
})

const emit = defineEmits(['error', 'open-preview'])

const icons = {
  point: Crosshair,
  color: Pipette,
  template: Image,
  yolo: ScanFace,
}

const REGION_KINDS = new Set(['color', 'template', 'yolo'])

const supportsRegion = computed(() => REGION_KINDS.has(t.value?.kind))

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
        type="button"
        :class="{ chosen: t.kind === kind }"
        :disabled="disabled"
        @click="switchKind(kind)"
      >
        <component :is="icons[kind]" />
        <span>{{ label }}</span>
      </button>
    </div>

    <template v-if="t.kind === 'point'">
      <div class="row">
        <label>
          横坐标 X
          <input
            type="number"
            required
            min="0"
            max="4294967295"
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
            v-model.number="t.y"
            :disabled="disabled"
          />
        </label>
      </div>
      <div class="roi-bar">
        <button
          type="button"
          class="tonal sm"
          :disabled="disabled"
          @click="openPreview('pick')"
        >
          <Crosshair />画面选点
        </button>
        <button
          type="button"
          class="outline sm"
          :disabled="disabled"
          @click="openPreview('detect')"
        >
          <ScanSearch />预览检测
        </button>
      </div>
    </template>

    <template v-else-if="t.kind === 'color'">
      <div class="row align">
        <label>
          目标颜色
          <div class="color-input-wrap">
            <input type="color" v-model="t.hex" :disabled="disabled" />
            <input
              type="text"
              required
              pattern="#[0-9a-fA-F]{6}"
              maxlength="7"
              class="mono"
              v-model="t.hex"
              :disabled="disabled"
              aria-label="十六进制颜色值"
            />
          </div>
        </label>
        <button
          type="button"
          class="tonal"
          :disabled="disabled"
          @click="openPreview('pick')"
        >
          <Pipette />画面取色
        </button>
      </div>
      <label>
        颜色容差 · ±{{ t.tolerance }}
        <input
          type="range"
          min="0"
          max="80"
          v-model.number="t.tolerance"
          :disabled="disabled"
        />
      </label>
    </template>

    <template v-else-if="t.kind === 'template'">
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
        <div class="mode-segment template-mode-seg" role="group" aria-label="匹配模式">
          <button
            v-for="(label, modeKey) in templateModes"
            :key="modeKey"
            type="button"
            :class="{ active: (t.mode || 'auto') === modeKey }"
            :disabled="disabled"
            @click="t.mode = modeKey"
          >
            {{ label }}
          </button>
        </div>
        <button
          type="button"
          class="tonal sm"
          :disabled="disabled"
          @click="openPreview('crop')"
        >
          <Crop />框选模板
        </button>
      </div>

      <div class="row">
        <label>
          最低相似度 · {{ t.threshold ?? 85 }}%
          <input
            type="range"
            min="50"
            max="100"
            v-model.number="t.threshold"
            :disabled="disabled"
          />
        </label>
        <label>
          颜色容差 · ±{{ t.tolerance ?? 12 }}
          <input
            type="range"
            min="0"
            max="80"
            v-model.number="t.tolerance"
            :disabled="disabled"
          />
        </label>
      </div>
    </template>

    <template v-else-if="t.kind === 'yolo'">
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
      <label>
        最低置信度 · {{ t.confidence }}%
        <input
          type="range"
          min="1"
          max="100"
          v-model.number="t.confidence"
          :disabled="disabled"
        />
      </label>
      <details>
        <summary>模型选项</summary>
        <div class="row">
          <label>
            类别编号
            <input
              type="number"
              min="0"
              placeholder="全部"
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
              v-model.number="t.size"
              :disabled="disabled"
            />
          </label>
        </div>
      </details>
    </template>

    <div v-if="supportsRegion" class="roi-bar">
      <span class="roi-badge" :class="{ active: !!t.region }">
        <Focus />
        <template v-if="t.region">
          <span class="mono">
            检测区域: ({{ t.region.x }}, {{ t.region.y }}) {{ t.region.width }}×{{ t.region.height }}
          </span>
          <button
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
        type="button"
        class="tonal-secondary sm"
        :disabled="disabled"
        @click="openPreview('roi')"
      >
        <Focus />框选检测区域
      </button>
      <button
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
