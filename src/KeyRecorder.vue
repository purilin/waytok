<script setup>
import { computed, onUnmounted, ref, watch } from 'vue'
import { Circle, Keyboard } from 'lucide-vue-next'

const chord = defineModel({ type: String, default: '' })

const props = defineProps({
  disabled: { type: Boolean, default: false },
})

const QUICK_KEYS = [
  { key: 'Return', glyph: '↵' },
  { key: 'Escape', glyph: '⎋' },
  { key: 'space', glyph: '␣' },
  { key: 'Tab', glyph: '⇥' },
  { key: 'e', glyph: '' },
  { key: 'f', glyph: '' },
]

const MODIFIER_KEYS = new Set([
  'Control',
  'Shift',
  'Alt',
  'Meta',
  'AltGraph',
  'OS',
  'Super',
  'Hyper',
])

const MODIFIER_NAMES = new Set(['ctrl', 'alt', 'shift', 'logo'])

const SPECIAL_KEY_MAP = {
  Enter: 'Return',
  ' ': 'space',
  Spacebar: 'space',
  Escape: 'Escape',
  Esc: 'Escape',
  Tab: 'Tab',
  Backspace: 'BackSpace',
  ArrowUp: 'Up',
  ArrowDown: 'Down',
  ArrowLeft: 'Left',
  ArrowRight: 'Right',
  Delete: 'Delete',
  Del: 'Delete',
  Insert: 'Insert',
  Home: 'Home',
  End: 'End',
  PageUp: 'Prior',
  PageDown: 'Next',
  '-': 'minus',
  '=': 'equal',
  '/': 'slash',
  '.': 'period',
  ',': 'comma',
  ';': 'semicolon',
  '[': 'bracketleft',
  ']': 'bracketright',
  '\\': 'backslash',
  "'": 'apostrophe',
  '`': 'grave',
}

const KEYCAP_LABELS = {
  ctrl: 'Ctrl',
  alt: 'Alt',
  shift: 'Shift',
  logo: 'Super',
  Return: 'Return ↵',
  Escape: 'Esc',
  space: 'Space ␣',
  Tab: 'Tab ⇥',
  BackSpace: '⌫ Back',
  Up: '↑',
  Down: '↓',
  Left: '←',
  Right: '→',
}

const recording = ref(false)

const keycapParts = computed(() => {
  const raw = (chord.value || '').trim()
  if (!raw) return []
  return raw
    .split('+')
    .map((part) => part.trim())
    .filter(Boolean)
    .map((part) => {
      const lower = part.toLowerCase()
      const isMod = MODIFIER_NAMES.has(lower)
      return {
        raw: part,
        label: KEYCAP_LABELS[isMod ? lower : part] || part,
        isMod,
      }
    })
})

function mapEventKeyToXkb(e) {
  const key = e.key
  if (!key || MODIFIER_KEYS.has(key)) return null

  if (SPECIAL_KEY_MAP[key]) return SPECIAL_KEY_MAP[key]
  if (/^F([1-9]|1[0-2])$/.test(key)) return key
  if (/^[a-zA-Z0-9]$/.test(key)) return key.toLowerCase()

  if (typeof e.code === 'string') {
    const digit = /^Digit([0-9])$/.exec(e.code)
    if (digit) return digit[1]
    const letter = /^Key([A-Z])$/.exec(e.code)
    if (letter) return letter[1].toLowerCase()
  }

  return null
}

function handleRecordKeydown(e) {
  if (!recording.value) return
  e.preventDefault()
  e.stopPropagation()

  if (MODIFIER_KEYS.has(e.key)) return

  const mods = []
  if (e.ctrlKey) mods.push('ctrl')
  if (e.altKey) mods.push('alt')
  if (e.shiftKey) mods.push('shift')
  if (e.metaKey) mods.push('logo')

  // Escape alone cancels recording cleanly
  if (e.key === 'Escape' && mods.length === 0) {
    stopRecording()
    return
  }

  const mapped = mapEventKeyToXkb(e)
  if (!mapped) return

  chord.value = mods.length ? `${mods.join('+')}+${mapped}` : mapped
  stopRecording()
}

function startRecording() {
  if (props.disabled || recording.value) return
  recording.value = true
  window.addEventListener('keydown', handleRecordKeydown, true)
}

function stopRecording() {
  if (!recording.value) return
  recording.value = false
  window.removeEventListener('keydown', handleRecordKeydown, true)
}

function toggleRecording() {
  if (recording.value) stopRecording()
  else startRecording()
}

function pickQuickKey(keyName) {
  if (props.disabled) return
  stopRecording()
  chord.value = keyName
}

watch(
  () => props.disabled,
  (isDisabled) => {
    if (isDisabled) stopRecording()
  },
)

onUnmounted(() => {
  stopRecording()
})
</script>

<template>
  <div class="key-recorder">
    <!-- Live Keycap Visualization Stage -->
    <div class="keycap-stage" :class="{ 'is-recording': recording }" aria-live="polite">
      <template v-if="recording">
        <kbd class="keycap keycap-listening">
          <Circle class="mini-icon record-dot" />按下任意键或组合键…
        </kbd>
        <small class="keycap-sub">单按 Esc 取消</small>
      </template>
      <template v-else-if="keycapParts.length">
        <template v-for="(part, idx) in keycapParts" :key="`${part.raw}-${idx}`">
          <span v-if="idx > 0" class="keycap-plus" aria-hidden="true">+</span>
          <kbd class="keycap mono" :class="part.isMod ? 'is-mod' : 'is-main'">
            {{ part.label }}
          </kbd>
        </template>
      </template>
      <small v-else class="keycap-sub">输入键名或点击右侧按钮录制</small>
    </div>

    <!-- Editable Chord Input + Record Toggle -->
    <div class="key-recorder-row">
      <input
        required
        v-model="chord"
        placeholder="ctrl+shift+s"
        aria-label="键名或组合键"
        :disabled="disabled"
      />
      <button
        type="button"
        class="key-record-btn"
        :class="recording ? 'danger sm' : 'tonal sm'"
        :aria-pressed="recording"
        :disabled="disabled"
        @click="toggleRecording"
      >
        <Circle v-if="recording" class="mini-icon record-dot" />
        <Keyboard v-else class="mini-icon" />
        {{ recording ? '取消录制' : '录制按键' }}
      </button>
    </div>

    <!-- Common Quick-Key Chips -->
    <div class="key-chips" role="group" aria-label="常用按键">
      <button
        v-for="item in QUICK_KEYS"
        :key="item.key"
        type="button"
        class="key-chip mono"
        :class="{ active: chord === item.key }"
        :disabled="disabled"
        @click="pickQuickKey(item.key)"
      >
        <span>{{ item.key }}</span>
        <span v-if="item.glyph" class="chip-glyph" aria-hidden="true">{{ item.glyph }}</span>
      </button>
    </div>
  </div>
</template>

<style scoped>
.key-recorder {
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.keycap-stage {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 6px;
  min-height: 44px;
  padding: 8px 12px;
  border-radius: 14px;
  background: var(--md-hero-glow, none), var(--md-surface-container-low, var(--soft));
  border: 1px solid color-mix(in srgb, var(--md-outline-variant) 65%, transparent);
  transition: border-color 200ms ease, box-shadow 200ms ease;
}

.keycap-stage.is-recording {
  border-color: var(--md-error);
  box-shadow: 0 0 0 3px color-mix(in srgb, var(--md-error) 16%, transparent);
}

.keycap {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  padding: 4px 10px;
  border-radius: 9px;
  font-size: 12px;
  font-weight: 660;
  line-height: 1.3;
  letter-spacing: 0.01em;
  border: 1px solid color-mix(in srgb, var(--md-outline-variant) 80%, transparent);
  box-shadow:
    inset 0 1px 0 var(--md-specular-rim, rgba(255, 255, 255, 0.5)),
    0 2px 0 color-mix(in srgb, var(--md-outline) 42%, transparent);
}

.keycap.is-mod {
  background: var(--md-secondary-container);
  color: var(--md-on-secondary-container);
  border-color: color-mix(in srgb, var(--md-secondary) 36%, transparent);
}

.keycap.is-main {
  background: var(--md-primary-container);
  color: var(--md-on-primary-container);
  border-color: color-mix(in srgb, var(--md-primary) 42%, transparent);
}

.keycap-listening {
  background: var(--md-error-container);
  color: var(--md-on-error-container);
  border-color: color-mix(in srgb, var(--md-error) 45%, transparent);
  font-family: var(--md-font-sans);
}

.keycap-plus {
  font-size: 12px;
  font-weight: 700;
  color: var(--md-on-surface-variant);
  opacity: 0.7;
}

.keycap-sub {
  margin-left: auto;
  font-size: 11.5px;
  color: var(--md-on-surface-variant);
}

.key-recorder-row {
  display: flex;
  align-items: center;
  gap: 8px;
}

.key-recorder-row input {
  flex: 1;
  min-width: 0;
  font-family: var(--md-font-mono);
}

.key-record-btn {
  flex-shrink: 0;
  white-space: nowrap;
  min-height: 40px;
  padding: 0 13px;
  font-size: 12.5px;
  font-weight: 600;
}

.record-dot {
  fill: currentColor;
  animation: live-breathe 1.2s ease-in-out infinite;
}

.key-chips {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 5px;
}

.key-chip {
  min-height: 27px;
  padding: 0 9px;
  font-size: 11.5px;
  font-weight: 580;
  gap: 4px;
  border-radius: 9px;
  background: var(--md-surface-container);
  color: var(--md-on-surface-variant);
  border: 1px solid var(--hairline, transparent);
  box-shadow: 0 1px 0 color-mix(in srgb, var(--md-outline-variant) 75%, transparent);
}

.key-chip:enabled:hover {
  color: var(--md-on-surface);
  background: var(--md-surface-container-high);
  transform: translateY(-1px);
}

.key-chip.active {
  background: var(--md-primary-container);
  color: var(--md-on-primary-container);
  border-color: color-mix(in srgb, var(--md-primary) 36%, transparent);
}

.chip-glyph {
  opacity: 0.68;
  font-size: 11px;
}
</style>
