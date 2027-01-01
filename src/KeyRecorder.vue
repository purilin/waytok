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
      <Transition name="md-panel-fade" mode="out-in">
        <div v-if="recording" key="recording" class="keycap-listening-row">
          <kbd class="keycap keycap-listening">
            <Circle class="mini-icon record-dot" />按下任意键或组合键…
          </kbd>
          <small class="keycap-sub">单按 Esc 取消</small>
        </div>
        <TransitionGroup
          v-else-if="keycapParts.length"
          key="caps"
          name="keycap-pop"
          tag="div"
          class="keycap-list"
        >
          <span
            v-for="(part, idx) in keycapParts"
            :key="`${part.raw}-${idx}`"
            class="keycap-token"
          >
            <span v-if="idx > 0" class="keycap-plus" aria-hidden="true">+</span>
            <kbd class="keycap mono" :class="part.isMod ? 'is-mod' : 'is-main'">
              {{ part.label }}
            </kbd>
          </span>
        </TransitionGroup>
        <small v-else key="empty" class="keycap-sub">输入键名或点击右侧按钮录制</small>
      </Transition>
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
        v-ripple
        type="button"
        class="key-record-btn"
        :class="recording ? 'danger sm is-recording' : 'tonal sm'"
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
        v-ripple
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
  position: relative;
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 6px;
  min-height: 46px;
  padding: 8px 12px;
  border-radius: var(--md-shape-md);
  background: var(--md-field-surface);
  border: 1.5px solid transparent;
  transition:
    border-color var(--md-dur-short4) var(--md-ease-standard),
    background-color var(--md-dur-short4) var(--md-ease-standard),
    box-shadow var(--md-dur-short4) var(--md-ease-standard);
}

.keycap-stage.is-recording {
  border-color: var(--md-error);
  background: color-mix(in srgb, var(--md-error-container) 34%, var(--md-field-surface));
  animation: md-record-ring 1.5s var(--md-ease-standard) infinite;
}

.keycap-listening-row {
  display: flex;
  align-items: center;
  gap: 8px;
  width: 100%;
  flex-wrap: wrap;
}

.keycap-list {
  display: inline-flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 6px;
}

.keycap-token {
  display: inline-flex;
  align-items: center;
  gap: 6px;
}

.keycap {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  padding: 4px 10px;
  border-radius: var(--md-shape-sm);
  font: var(--md-type-label-md);
  font-family: var(--md-font-mono);
  line-height: 1.3;
  letter-spacing: 0.01em;
  box-shadow: 0 2px 0 color-mix(in srgb, var(--md-outline) 36%, transparent);
}

.keycap.is-mod {
  background: var(--md-secondary-container);
  color: var(--md-on-secondary-container);
}

.keycap.is-main {
  background: var(--md-primary-container);
  color: var(--md-on-primary-container);
}

.keycap-listening {
  background: var(--md-error-container);
  color: var(--md-on-error-container);
  font-family: var(--md-font-sans);
  box-shadow: none;
}

.keycap-plus {
  font-size: 12px;
  font-weight: 700;
  color: var(--md-on-surface-variant);
  opacity: 0.72;
}

.keycap-sub {
  margin-left: auto;
  font: var(--md-type-body-sm);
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
  padding: 0 14px;
  font: var(--md-type-label-md);
}

.key-record-btn.is-recording {
  animation: md-record-ring 1.5s var(--md-ease-standard) infinite;
}

.record-dot {
  fill: currentColor;
  animation: live-breathe 1.2s ease-in-out infinite;
}

.key-chips {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 6px;
}

.key-chip {
  min-height: 28px;
  padding: 0 10px;
  font: var(--md-type-label-sm);
  font-family: var(--md-font-mono);
  gap: 4px;
  border-radius: var(--md-shape-sm);
  background: var(--md-field-surface);
  color: var(--md-on-surface-variant);
  box-shadow: 0 1px 0 color-mix(in srgb, var(--md-outline-variant) 75%, transparent);
}

.key-chip:enabled:hover {
  color: var(--md-on-surface);
  transform: translateY(-1px);
}

.key-chip.active {
  background: var(--md-primary-container);
  color: var(--md-on-primary-container);
  box-shadow: none;
}

.chip-glyph {
  opacity: 0.7;
  font-size: 11px;
}

@keyframes md-record-ring {
  0%, 100% {
    box-shadow: 0 0 0 0 color-mix(in srgb, var(--md-error) 36%, transparent);
  }
  50% {
    box-shadow: 0 0 0 5px color-mix(in srgb, var(--md-error) 0%, transparent);
  }
}
</style>
