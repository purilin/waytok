<script setup>
import { computed } from 'vue'
import { Crosshair, MousePointerClick, RotateCcw, AlertTriangle, Sparkles } from 'lucide-vue-next'

const step = defineModel({ required: true })

const props = defineProps({
  disabled: { type: Boolean, default: false },
  hasUpstreamHit: { type: Boolean, default: false },
})

const BUTTONS = [
  { id: 'left', label: '左键', badge: 'L' },
  { id: 'double', label: '双击', badge: '2×' },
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
          :class="{ active: !isCurrent }"
          :aria-pressed="!isCurrent"
          :disabled="disabled"
          @click="setTarget('hit')"
        >
          <span class="mode-icon-ring">
            <Crosshair class="mini-icon" />
          </span>
          <span class="mode-copy">
            <span class="mode-title">移动到命中点</span>
            <span class="mode-sub">跟随识别 / 坐标</span>
          </span>
        </button>

        <button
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

      <div v-if="isCurrent" class="mouse-mode-badge">
        <Sparkles class="mini-icon" />
        <span>不移动光标，适合 3D 游戏与锁视角场景</span>
      </div>
    </div>

    <!-- Expressive Button Quick-Select Pills -->
    <div class="mouse-button-group" role="group" aria-label="鼠标操作">
      <button
        v-for="btn in BUTTONS"
        :key="btn.id"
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
    <div v-if="step.button !== 'move'" class="mouse-hold-card">
      <div class="mouse-hold-row">
        <span class="mouse-field-label">按住时长</span>
        <div class="mouse-hold-chips" role="group" aria-label="按住时长预设">
          <button
            v-for="preset in HOLD_PRESETS"
            :key="preset.value"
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

    <!-- Relative Offset Section (ONLY rendered when targeting hit) -->
    <template v-if="!isCurrent">
      <small v-if="!hasUpstreamHit" class="mouse-upstream-warn">
        <AlertTriangle class="mini-icon" />
        <span>此步骤前无视觉/坐标命中点，运行时将自动改为原地点击；建议直接选「原地点击」</span>
      </small>

      <details class="mouse-offset-details" @vue:mounted="({ el }) => { el.open = !!(step.dx || step.dy) }">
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
  grid-template-columns: 1fr 1fr;
  gap: 8px;
}

.mouse-mode-tile {
  display: flex;
  align-items: center;
  justify-content: flex-start;
  text-align: left;
  gap: 9px;
  padding: 9px 11px;
  min-height: 50px;
  border-radius: 15px;
  background: var(--md-surface-container-low, var(--soft));
  color: var(--md-on-surface-variant);
  border: 1.5px solid color-mix(in srgb, var(--md-outline-variant) 65%, transparent);
  transition:
    background-color 200ms var(--md-ease-emphasized, ease),
    border-color 200ms var(--md-ease-emphasized, ease),
    border-radius 280ms var(--md-spring-spatial, ease),
    box-shadow 220ms ease,
    transform 160ms ease;
}

.mouse-mode-tile:enabled:hover {
  background: var(--md-surface-container);
  color: var(--md-on-surface);
  border-color: var(--md-outline);
}

.mouse-mode-tile.active {
  background: var(--md-hero-glow, none), var(--md-primary-container);
  color: var(--md-on-primary-container);
  border-color: color-mix(in srgb, var(--md-primary) 52%, transparent);
  border-radius: 12px;
  box-shadow: inset 0 1px 0 var(--md-specular-rim, rgba(255, 255, 255, 0.4)), var(--md-elev-1);
}

.mode-icon-ring {
  width: 30px;
  height: 30px;
  border-radius: 10px;
  display: grid;
  place-items: center;
  flex-shrink: 0;
  background: color-mix(in srgb, var(--md-on-surface) 7%, transparent);
  color: inherit;
  transition: background-color 200ms ease, transform 220ms var(--md-spring-spatial, ease);
}

.mouse-mode-tile.active .mode-icon-ring {
  background: var(--md-primary);
  color: var(--md-on-primary);
  transform: scale(1.04);
}

.mode-copy {
  display: flex;
  flex-direction: column;
  min-width: 0;
  line-height: 1.25;
}

.mode-title {
  font-size: 12.5px;
  font-weight: 650;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.mode-sub {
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
  padding: 6px 11px;
  border-radius: var(--md-shape-full, 9999px);
  background: var(--md-accent-soft, var(--surface-wash));
  border: 1px solid color-mix(in srgb, var(--md-primary) 24%, transparent);
  color: var(--md-on-primary-container);
  font-size: 12px;
  font-weight: 540;
}

.mouse-mode-badge svg {
  color: var(--md-primary);
  flex-shrink: 0;
}

.mouse-button-group {
  display: flex;
  flex-wrap: wrap;
  gap: 5px;
  padding: 4px;
  border-radius: 14px;
  background: var(--md-surface-container-low, var(--soft));
  border: 1px solid var(--hairline, rgba(23, 23, 27, 0.085));
}

.mouse-pill {
  flex: 1 1 auto;
  min-width: 58px;
  min-height: 32px;
  padding: 0 10px;
  font-size: 12.5px;
  font-weight: 580;
  gap: 5px;
  border-radius: 10px;
  background: transparent;
  color: var(--md-on-surface-variant);
  border: 1px solid transparent;
}

.mouse-pill:enabled:hover {
  color: var(--md-on-surface);
  background: var(--surface-hover, rgba(23, 23, 27, 0.05));
}

.mouse-pill.active {
  background: var(--md-primary);
  color: var(--md-on-primary);
  box-shadow: inset 0 1px 0 rgba(255, 255, 255, 0.25), var(--md-elev-1);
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
  padding: 9px 11px;
  border-radius: 13px;
  background: var(--md-surface-container-low, var(--soft));
  border: 1px solid var(--hairline, rgba(23, 23, 27, 0.085));
}

.mouse-hold-row {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 6px;
}

.mouse-field-label {
  font-size: 12px;
  font-weight: 600;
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
  min-height: 27px;
  padding: 0 9px;
  font-size: 12px;
  font-weight: 560;
  border-radius: var(--md-shape-full, 9999px);
  background: var(--md-surface-container);
  color: var(--md-on-surface-variant);
  border: 1px solid transparent;
}

.mouse-chip:enabled:hover {
  color: var(--md-on-surface);
  background: var(--md-surface-container-high);
}

.mouse-chip.active {
  background: var(--md-tertiary-container);
  color: var(--md-on-tertiary-container);
  border-color: color-mix(in srgb, var(--md-tertiary) 35%, transparent);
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
  border-radius: 8px;
  text-align: right;
  font-family: var(--md-font-mono);
}

.mouse-unit {
  font-size: 11.5px;
  color: var(--md-on-surface-variant);
}

.hold-meter {
  height: 5px;
  border-radius: var(--md-shape-full, 9999px);
  background: var(--md-surface-container-highest);
  overflow: hidden;
}

.hold-meter-fill {
  height: 100%;
  border-radius: var(--md-shape-full, 9999px);
  background: linear-gradient(90deg, var(--md-primary), var(--md-tertiary));
  transition: width 240ms var(--md-spring-gentle, ease);
}

.hold-meter-fill.is-instant {
  background: var(--md-outline);
  opacity: 0.55;
}

.mouse-upstream-warn {
  display: flex;
  align-items: flex-start;
  gap: 7px;
  padding: 8px 11px;
  border-radius: 12px;
  background: color-mix(in srgb, var(--md-tertiary-container) 55%, transparent);
  border: 1px solid color-mix(in srgb, var(--md-tertiary) 30%, transparent);
  color: var(--md-on-tertiary-container);
  font-size: 12px;
  line-height: 1.45;
}

.mouse-upstream-warn svg {
  margin-top: 2px;
  color: var(--md-tertiary);
  flex-shrink: 0;
}

.mouse-offset-details {
  padding: 8px 11px;
  border-radius: 13px;
  background: var(--md-surface-container-low, var(--soft));
  border: 1px solid var(--hairline, rgba(23, 23, 27, 0.085));
}

.mouse-offset-badge {
  margin-left: 8px;
  padding: 2px 8px;
  border-radius: var(--md-shape-full, 9999px);
  background: var(--md-primary-container);
  color: var(--md-on-primary-container);
  font-size: 11px;
  font-weight: 640;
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
