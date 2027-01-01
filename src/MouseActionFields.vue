<script setup>
import { computed, nextTick, ref, watch } from 'vue'
import { Crosshair, MousePointerClick, RotateCcw, AlertTriangle, Sparkles } from 'lucide-vue-next'
import { useSlidingIndicator } from './motion'

const step = defineModel({ required: true })

const props = defineProps({
  disabled: { type: Boolean, default: false },
  hasUpstreamHit: { type: Boolean, default: false },
})

defineEmits(['pick-mouse'])
const isHit = computed(() => (step.value.target ?? 'hit') === 'hit')

const BUTTONS = [
  { id: 'left', label: '左键', badge: 'L' },
  { id: 'right', label: '右键', badge: 'R' },
  { id: 'middle', label: '中键', badge: 'M' },
  { id: 'move', label: '仅移动', badge: '↗' },
]

const HOLD_PRESETS = [
  { value: 0, label: '瞬时' },
  { value: 30, label: '30ms' },
  { value: 80, label: '80ms' },
  { value: 200, label: '200ms' },
]

const isCurrent = computed(() => step.value?.target === 'current')
const hasOffset = computed(() => Boolean(step.value?.dx || step.value?.dy))

const buttonGroupRef = ref(null)
const {
  indicatorStyle: buttonIndicatorStyle,
  sync: syncButtonIndicator,
} = useSlidingIndicator(buttonGroupRef, 'button.active', 'x')

watch(
  [() => step.value?.button, isCurrent],
  () => {
    nextTick(() => syncButtonIndicator())
  },
  { flush: 'post' },
)
const holdValue = computed({
  get: () => (Number.isFinite(step.value?.hold) ? step.value.hold : 0),
  set: (v) => {
    const n = Number(v)
    step.value.hold = Number.isFinite(n) && n > 0 ? Math.min(10000, Math.round(n)) : 0
  },
})

// Visual hold meter percentage (logarithmic feel so 0..500ms reads cleanly)
const holdBarPercent = computed(() => {
  const ms = holdValue.value
  if (ms <= 0) return 6
  const ratio = Math.log10(ms + 10) / Math.log10(1010)
  return Math.min(100, Math.max(12, Math.round(ratio * 100)))
})

function setTarget(nextTarget) {
  if (props.disabled) return
  step.value.target = nextTarget
  if (step.value.target !== 'hit') {
    for (const axis of ['dx', 'dy']) {
      if (!Number.isInteger(step.value[axis])) step.value[axis] = 0
    }
  }
  if (nextTarget !== 'point') {
    for (const axis of ['x', 'y']) {
      const pos = step.value[axis]
      if (!Number.isInteger(pos) || pos < 0 || pos > 4294967295) delete step.value[axis]
    }
  } else {
    step.value.x ??= 400
    step.value.y ??= 300
  }
  if (nextTarget === 'current' && step.value.button === 'move') {
    step.value.button = 'left'
  }
}

function setButton(btnId) {
  if (props.disabled) return
  if (btnId === 'move' && isCurrent.value) return
  step.value.button = btnId
}

function resetOffsets() {
  if (props.disabled) return
  step.value.dx = 0
  step.value.dy = 0
}
</script>

<template>
  <div class="mouse-fields">
    <!-- Expressive Target Mode Tiles -->
    <div class="mouse-target-block">
      <div class="mouse-mode-tiles" role="group" aria-label="点击位置模式">
        <button
          type="button"
          class="mouse-mode-tile"
          :class="{ active: step.target === 'point' }"
          :aria-pressed="step.target === 'point'"
          :disabled="disabled"
          @click="setTarget('point')"
        >
          <span class="mode-icon-ring"><Crosshair class="mini-icon" /></span>
          <span class="mode-copy">
            <span class="mode-title">指定坐标</span>
            <span class="mode-sub">画面中的固定位置</span>
          </span>
        </button>

        <button
          v-ripple
          type="button"
          class="mouse-mode-tile"
          :class="{ active: isHit }"
          :aria-pressed="isHit"
          :disabled="disabled"
          @click="setTarget('hit')"
        >
          <span class="mode-icon-ring">
            <Crosshair class="mini-icon" />
          </span>
          <span class="mode-copy">
            <span class="mode-title">移动到命中点</span>
            <span class="mode-sub">跟随识别结果</span>
          </span>
        </button>

        <button
          v-ripple
          type="button"
          class="mouse-mode-tile"
          :class="{ active: isCurrent }"
          :aria-pressed="isCurrent"
          :disabled="disabled"
          @click="setTarget('current')"
        >
          <span class="mode-icon-ring">
            <MousePointerClick class="mini-icon" />
          </span>
          <span class="mode-copy">
            <span class="mode-title">原地点击</span>
            <span class="mode-sub">3D / 锁视角安全</span>
          </span>
        </button>
      </div>

      <div v-if="step.target === 'point'" class="line wrap">
        <label v-for="axis in ['x', 'y']" :key="axis" class="spacer">
          {{ axis === 'x' ? '横坐标 X' : '纵坐标 Y' }}
          <input type="number" required min="0" max="4294967295" class="mono"
            v-model.number="step[axis]" :disabled="disabled" />
        </label>
        <button type="button" class="tonal sm" :disabled="disabled" @click="$emit('pick-mouse', step)">
          <Crosshair />画面选点
        </button>
      </div>
      <Transition name="md-panel-fade">
        <div v-if="isCurrent" class="mouse-mode-badge">
          <Sparkles class="mini-icon" />
          <span>不移动光标，适合 3D 游戏与锁视角场景</span>
        </div>
      </Transition>
    </div>

    <!-- Expressive Button Quick-Select Pills with Sliding Indicator -->
    <div ref="buttonGroupRef" class="mouse-button-group has-indicator" role="group" aria-label="鼠标操作">
      <span
        class="md-seg-indicator is-primary is-rounded-md"
        :style="buttonIndicatorStyle"
        aria-hidden="true"
      />
      <button
        v-for="btn in BUTTONS"
        :key="btn.id"
        v-ripple
        type="button"
        class="mouse-pill"
        :class="{ active: (step.button || 'left') === btn.id }"
        :aria-pressed="(step.button || 'left') === btn.id"
        :disabled="disabled || (btn.id === 'move' && isCurrent)"
        @click="setButton(btn.id)"
      >
        <span class="pill-glyph mono" aria-hidden="true">{{ btn.badge }}</span>
        <span>{{ btn.label }}</span>
      </button>
    </div>

    <!-- Press Hold Duration with Visual Meter Bar -->
    <Transition name="md-panel-fade">
      <div v-if="step.button !== 'move'" class="mouse-hold-card">
        <div class="mouse-hold-row">
          <span class="mouse-field-label">按住时长</span>
          <div class="mouse-hold-chips" role="group" aria-label="按住时长预设">
            <button
              v-for="preset in HOLD_PRESETS"
              :key="preset.value"
              v-ripple
              type="button"
              class="mouse-chip"
              :class="{ active: holdValue === preset.value }"
              :disabled="disabled"
              @click="holdValue = preset.value"
            >
              {{ preset.label }}
            </button>
          </div>
          <div class="mouse-hold-input">
            <input
              type="number"
              min="0"
              max="10000"
              step="5"
              aria-label="自定义按住时长（毫秒）"
              v-model.number="holdValue"
              :disabled="disabled"
            />
            <span class="mouse-unit mono">ms</span>
          </div>
        </div>

        <div class="hold-meter" aria-hidden="true">
          <div
            class="hold-meter-fill"
            :class="{ 'is-instant': holdValue === 0 }"
            :style="{ width: `${holdBarPercent}%` }"
          ></div>
        </div>
      </div>
    </Transition>

    <!-- Relative Offset Section (ONLY rendered when targeting hit; synchronous unmount for instant DOM reactivity) -->
    <template v-if="isHit">
      <small v-if="!hasUpstreamHit" class="mouse-upstream-warn md-reveal-in">
        <AlertTriangle class="mini-icon" />
        <span>此步骤前无命中点。无偏移的点击会原地执行，仅移动或使用偏移需要先检测目标。</span>
      </small>

      <details
        class="mouse-offset-details md-reveal-in"
        @vue:mounted="({ el }) => { el.open = !!(step.dx || step.dy) }"
      >
        <summary>
          <span>相对命中点偏移</span>
          <span v-if="hasOffset" class="mouse-offset-badge mono">
            {{ step.dx >= 0 ? `+${step.dx}` : step.dx }}, {{ step.dy >= 0 ? `+${step.dy}` : step.dy }} px
          </span>
        </summary>
        <div class="mouse-offset-grid">
          <div class="row">
            <label>
              向右 px
              <input
                type="number"
                required
                v-model.number="step.dx"
                :disabled="disabled"
              />
            </label>
            <label>
              向下 px
              <input
                type="number"
                required
                v-model.number="step.dy"
                :disabled="disabled"
              />
            </label>
          </div>
          <div v-if="hasOffset" class="mouse-offset-actions">
            <button
              v-ripple
              type="button"
              class="outline sm"
              :disabled="disabled"
              @click="resetOffsets"
            >
              <RotateCcw class="mini-icon" />归零
            </button>
          </div>
        </div>
      </details>
    </template>
  </div>
</template>

<style scoped>
.mouse-fields {
  display: flex;
  flex-direction: column;
  gap: 11px;
}

.mouse-target-block {
  display: flex;
  flex-direction: column;
  gap: 7px;
}

.mouse-mode-tiles {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(min(100%, 152px), 1fr));
  gap: 8px;
}

.mouse-mode-tile {
  display: flex;
  align-items: center;
  justify-content: flex-start;
  text-align: left;
  gap: 10px;
  padding: 10px 12px;
  min-height: 52px;
  border-radius: var(--md-shape-lg);
  background: var(--md-card-surface);
  color: var(--md-on-surface-variant);
  border: 1px solid var(--md-card-border);
  transition:
    background-color var(--md-dur-short4) var(--md-ease-standard),
    color var(--md-dur-short4) var(--md-ease-standard),
    border-color var(--md-dur-short4) var(--md-ease-standard),
    border-radius var(--md-dur-medium1) var(--md-spring-spatial),
    transform var(--md-dur-short3) var(--md-spring-spatial);
}

.mouse-mode-tile:enabled:hover {
  color: var(--md-on-surface);
  border-color: var(--md-outline);
}

.mouse-mode-tile.active {
  background: var(--md-primary-container);
  color: var(--md-on-primary-container);
  border-color: transparent;
  border-radius: var(--md-shape-md);
}

.mode-icon-ring {
  width: 30px;
  height: 30px;
  border-radius: var(--md-shape-sm);
  display: grid;
  place-items: center;
  flex-shrink: 0;
  background: var(--md-nested-surface);
  color: inherit;
  transition:
    background-color var(--md-dur-short3) var(--md-ease-standard),
    color var(--md-dur-short3) var(--md-ease-standard),
    transform var(--md-dur-short4) var(--md-spring-expressive);
}

.mouse-mode-tile.active .mode-icon-ring {
  background: var(--md-primary);
  color: var(--md-on-primary);
  transform: scale(1.06);
}

.mode-copy {
  display: flex;
  flex-direction: column;
  min-width: 0;
  line-height: 1.25;
}

.mode-title {
  font: var(--md-type-label-md);
  font-size: 12.5px;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.mode-sub {
  font: var(--md-type-body-sm);
  font-size: 11px;
  opacity: 0.78;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.mouse-mode-badge {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  padding: 6px 12px;
  border-radius: var(--md-shape-full);
  background: var(--md-primary-container);
  color: var(--md-on-primary-container);
  font: var(--md-type-label-md);
  font-weight: 500;
}

.mouse-mode-badge svg {
  color: var(--md-primary);
  flex-shrink: 0;
}

.mouse-button-group {
  position: relative;
  display: flex;
  flex-wrap: wrap;
  gap: 4px;
  padding: 4px;
  border-radius: var(--md-shape-lg);
  background: var(--md-field-surface);
}

.mouse-pill {
  position: relative;
  z-index: 1;
  flex: 1 1 auto;
  min-width: 58px;
  min-height: 32px;
  padding: 0 10px;
  font: var(--md-type-label-md);
  gap: 5px;
  border-radius: var(--md-shape-md);
  background: transparent;
  color: var(--md-on-surface-variant);
}

.mouse-pill:enabled:hover {
  color: var(--md-on-surface);
}

.mouse-pill.active {
  background: var(--md-primary);
  color: var(--md-on-primary);
}

.mouse-button-group.has-indicator .mouse-pill.active {
  background: transparent;
}

.pill-glyph {
  font-size: 10.5px;
  font-weight: 700;
  padding: 1px 4px;
  border-radius: 5px;
  background: color-mix(in srgb, currentColor 14%, transparent);
  line-height: 1.2;
}

.mouse-hold-card {
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding: 10px 12px;
  border-radius: var(--md-shape-md);
  background: var(--md-field-surface);
}

.mouse-hold-row {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 6px;
}

.mouse-field-label {
  font: var(--md-type-label-md);
  color: var(--md-on-surface-variant);
  margin-right: 2px;
}

.mouse-hold-chips {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  flex-wrap: wrap;
}

.mouse-chip {
  min-height: 28px;
  padding: 0 10px;
  font: var(--md-type-label-sm);
  border-radius: var(--md-shape-sm);
  background: var(--md-card-surface);
  color: var(--md-on-surface-variant);
}

.mouse-chip:enabled:hover {
  color: var(--md-on-surface);
}

.mouse-chip.active {
  background: var(--md-tertiary-container);
  color: var(--md-on-tertiary-container);
}

.mouse-hold-input {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  margin-left: auto;
}

.mouse-hold-input input {
  width: 74px;
  min-height: 28px;
  padding: 3px 8px;
  font-size: 12.5px;
  border-radius: var(--md-shape-sm);
  text-align: right;
  font-family: var(--md-font-mono);
}

.mouse-unit {
  font-size: 11.5px;
  color: var(--md-on-surface-variant);
}

.hold-meter {
  height: 6px;
  border-radius: var(--md-shape-full);
  background: var(--md-surface-container-highest);
  overflow: hidden;
}

.hold-meter-fill {
  height: 100%;
  border-radius: var(--md-shape-full);
  background: var(--md-primary);
  transition: width var(--md-dur-medium1) var(--md-ease-emphasized);
}

.hold-meter-fill.is-instant {
  background: var(--md-outline);
  opacity: 0.55;
}

.mouse-upstream-warn {
  display: flex;
  align-items: flex-start;
  gap: 7px;
  padding: 8px 12px;
  border-radius: var(--md-shape-md);
  background: var(--md-tertiary-container);
  color: var(--md-on-tertiary-container);
  font: var(--md-type-body-sm);
  line-height: 1.45;
}

.mouse-upstream-warn svg {
  margin-top: 2px;
  color: var(--md-tertiary);
  flex-shrink: 0;
}

.mouse-offset-details {
  padding: 10px 12px;
  border-radius: var(--md-shape-md);
  background: var(--md-field-surface);
}

.mouse-offset-badge {
  margin-left: 8px;
  padding: 2px 8px;
  border-radius: var(--md-shape-full);
  background: var(--md-primary-container);
  color: var(--md-on-primary-container);
  font: var(--md-type-label-sm);
}

.mouse-offset-grid {
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.mouse-offset-actions {
  display: flex;
  justify-content: flex-end;
}
</style>
