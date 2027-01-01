<script setup>
import { computed, nextTick, onBeforeUnmount, ref, useId } from 'vue'
import { ChevronDown, Gamepad2, Monitor } from 'lucide-vue-next'
import ContextMenu from './ContextMenu.vue'

const props = defineProps({
  modelValue: { type: String, default: '' },
  screens: { type: Array, default: () => [] },
  disabled: { type: Boolean, default: false },
})
const emit = defineEmits(['update:modelValue', 'refresh', 'notice'])
const ALIAS_KEY = 'waytok.sessionAliases', ALIAS_MAX = 48
const listboxId = useId()
const optionId = (index) => `${listboxId}-option-${index}`
const rootRef = ref(null), triggerRef = ref(null), contextMenu = ref(null)
const aliasDialog = ref(null), aliasInput = ref(null), aliasTarget = ref(null)
const aliasDraft = ref(''), open = ref(false), activeIndex = ref(-1)
function readAliases() {
  try {
    const parsed = JSON.parse(localStorage.getItem(ALIAS_KEY) || '{}')
    return parsed && typeof parsed === 'object' && !Array.isArray(parsed) ? parsed : {}
  } catch { return {} }
}
const aliases = ref(readAliases())
const aliasOf = (screen) => {
  const alias = aliases.value[screen?.name]
  return typeof alias === 'string' ? alias.trim() : ''
}
const selected = computed(() => props.screens.find((s) => s.name === props.modelValue) || null)
const selectedLabel = computed(() => selected.value ? aliasOf(selected.value) || selected.value.name : props.modelValue || '选择会话')
const selectedIsGamepad = computed(() => String(selected.value?.name || '').startsWith('gamescope'))
const selectedOnline = computed(() => Boolean(selected.value?.online))
const activeOptionId = computed(() => open.value && activeIndex.value >= 0 ? optionId(activeIndex.value) : undefined)
function closeMenu() {
  if (!open.value) return
  open.value = false; activeIndex.value = -1
  document.removeEventListener('pointerdown', onDocumentPointerDown, true)
}
function openMenu() {
  if (props.disabled) return
  const current = props.screens.findIndex((s) => s.name === props.modelValue)
  activeIndex.value = current >= 0 ? current : props.screens.length ? 0 : -1
  open.value = true
  document.addEventListener('pointerdown', onDocumentPointerDown, true)
}
function onDocumentPointerDown(event) {
  if (!rootRef.value?.contains(event.target)) closeMenu()
}
function select(screen) {
  emit('update:modelValue', screen.name); closeMenu()
  triggerRef.value?.focus()
}
function onTriggerKeydown(event) {
  if (props.disabled) return
  if (event.key === 'Tab') closeMenu()
  const count = props.screens.length
  if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
    event.preventDefault()
    if (!open.value) { openMenu(); return }
    if (!count) return
    const step = event.key === 'ArrowDown' ? 1 : -1
    activeIndex.value = (activeIndex.value + step + count) % count
  } else if (event.key === 'Enter') {
    if (!open.value) { event.preventDefault(); openMenu(); return }
    const screen = props.screens[activeIndex.value]
    if (screen) { event.preventDefault(); select(screen) }
  } else if (event.key === 'Escape' && open.value) {
    event.preventDefault(); closeMenu(); triggerRef.value?.focus()
  }
}
function applyAlias(next, message) {
  aliases.value = next
  try {
    localStorage.setItem(ALIAS_KEY, JSON.stringify(next))
    emit('notice', message)
  } catch { emit('notice', '别名保存失败') }
}
function openAliasDialog(screen) {
  aliasTarget.value = screen; aliasDraft.value = aliasOf(screen)
  aliasDialog.value?.showModal()
  nextTick(() => { aliasInput.value?.focus(); aliasInput.value?.select() })
}
function submitAlias() {
  const name = aliasTarget.value?.name
  if (!name) return
  const draft = aliasDraft.value.trim().slice(0, ALIAS_MAX)
  const value = draft && draft !== name ? draft : ''
  const next = { ...aliases.value }
  if (value) next[name] = value
  else delete next[name]
  applyAlias(next, value ? `已设置别名：${value}` : '已清除别名')
  aliasDialog.value?.close()
}
function clearAlias(screen) {
  const name = screen?.name
  if (!name || !aliases.value[name]) return
  const next = { ...aliases.value }; delete next[name]
  applyAlias(next, '已清除别名')
}
async function copyName(screen) {
  const name = String(screen?.name || '')
  if (!name) return
  try {
    await navigator.clipboard.writeText(name); emit('notice', '已复制会话名')
  } catch { emit('notice', '复制失败') }
}
function openContext(event, screen) {
  closeMenu()
  contextMenu.value?.open(event, [
    { label: '设置别名', action: () => openAliasDialog(screen) },
    { label: '清除别名', action: () => clearAlias(screen), disabled: !aliasOf(screen) },
    { label: '复制会话名', action: () => copyName(screen) },
    { label: '刷新', action: () => emit('refresh') },
  ])
}
onBeforeUnmount(closeMenu)
</script>

<template>
  <div ref="rootRef" class="session-select">
    <button ref="triggerRef" v-ripple type="button" class="session-trigger" role="combobox"
      aria-label="目标会话" aria-haspopup="listbox" :aria-expanded="open"
      :aria-controls="listboxId" :aria-activedescendant="activeOptionId"
      :disabled="disabled" :title="selected ? `${selectedLabel} (${selected.name})` : selectedLabel"
      @click="open ? closeMenu() : openMenu()" @keydown="onTriggerKeydown">
      <component :is="selectedIsGamepad ? Gamepad2 : Monitor" class="lead-icon" aria-hidden="true" />
      <span class="online-dot" :class="{ 'is-online': selectedOnline }" aria-hidden="true" />
      <span class="trigger-label">{{ selectedLabel }}</span>
      <ChevronDown class="chevron" :class="{ 'is-open': open }" aria-hidden="true" />
    </button>
    <Transition name="session-pop">
    <div v-if="open" :id="listboxId" class="session-dropdown" role="listbox" aria-label="会话列表">
      <button v-for="(screen, index) in screens" :id="optionId(index)" :key="screen.name"
        type="button" class="session-option" tabindex="-1" role="option" :aria-selected="screen.name === modelValue"
        :class="{ 'is-active': index === activeIndex, 'is-selected': screen.name === modelValue }"
        @mouseenter="activeIndex = index" @click="select(screen)"
        @contextmenu.prevent="openContext($event, screen)">
        <span class="option-status" :class="{ 'is-online': screen.online }">
          <span class="online-dot" :class="{ 'is-online': screen.online }" aria-hidden="true" />
          {{ screen.online ? '在线' : '离线' }}
        </span>
        <span class="option-main">
          <span class="option-name">{{ screen.name }}</span>
          <span v-if="aliasOf(screen)" class="option-alias">{{ aliasOf(screen) }}</span>
        </span>
        <span class="option-caps">
          <span class="cap" :class="{ 'is-ok': screen.capture }">截图</span>
          <span class="cap" :class="{ 'is-ok': screen.mouse }">鼠标</span>
          <span class="cap" :class="{ 'is-ok': screen.keyboard }">键盘</span>
        </span>
      </button>
    </div>
    </Transition>
    <ContextMenu ref="contextMenu" />
    <dialog ref="aliasDialog" class="alias-dialog">
      <form @submit.prevent="submitAlias">
        <h3>设置别名</h3>
        <p class="alias-name">{{ aliasTarget?.name }}</p>
        <input ref="aliasInput" v-model="aliasDraft" type="text" :maxlength="ALIAS_MAX" placeholder="输入别名（留空清除）" />
        <div class="alias-actions">
          <button type="button" class="ghost" @click="aliasDialog?.close()">取消</button>
          <button type="submit" class="primary">保存</button>
        </div>
      </form>
    </dialog>
  </div>
</template>

<style scoped>
.session-select { position: relative; display: inline-flex; min-width: 180px; }
.session-trigger {
  display: flex; align-items: center; gap: 8px;
  width: 100%; min-height: 40px; padding: 8px 12px;
  border: 1px solid var(--md-outline-variant); border-radius: var(--md-shape-full);
  background: var(--md-surface-container-lowest); color: var(--md-on-surface);
  font: var(--md-type-label-lg); cursor: pointer;
  transition: background var(--md-dur-short3) var(--md-ease-standard);
}
.session-trigger:disabled { opacity: 0.5; cursor: not-allowed; }
.lead-icon { width: 18px; height: 18px; color: var(--md-primary); }
.online-dot {
  width: 8px; height: 8px; border-radius: 50%;
  background: var(--md-outline-variant); flex: none;
}
.online-dot.is-online { background: var(--md-primary); box-shadow: 0 0 0 3px color-mix(in srgb, var(--md-primary) 18%, transparent); }
.trigger-label {
  flex: 1; min-width: 0; overflow: hidden;
  text-overflow: ellipsis; white-space: nowrap; text-align: left;
}
.chevron {
  width: 16px; height: 16px; color: var(--md-on-surface-variant);
  flex: none; transition: transform var(--md-dur-short4) var(--md-spring-expressive);
}
.chevron.is-open { transform: rotate(180deg); }
.session-dropdown {
  position: absolute; top: calc(100% + 6px); left: 0;
  z-index: 40;
  display: flex; flex-direction: column; gap: 2px;
  min-width: 280px; max-height: 320px; overflow-y: auto;
  padding: 6px; border: 1px solid var(--md-card-border); border-radius: 16px;
  background: var(--md-surface-container-high); box-shadow: var(--md-elev-4);
}
.session-option {
  display: grid; grid-template-columns: auto 1fr auto; align-items: center;
  gap: 10px; width: 100%; padding: 10px 12px;
  border: 0; border-radius: var(--md-shape-md); background: transparent;
  color: var(--md-on-surface); text-align: left; cursor: pointer;
  transition: background var(--md-dur-short2) var(--md-ease-standard);
}
.session-option:hover, .session-option.is-active {
  background: color-mix(in srgb, var(--md-primary) 10%, transparent);
}
.session-option.is-selected { background: var(--md-secondary-container); }
.option-status { display: inline-flex; align-items: center; gap: 6px; }
.option-status.is-online { color: var(--md-primary); }
.option-main { display: flex; flex-direction: column; min-width: 0; }
.option-name, .option-alias { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.option-name { font: var(--md-type-label-lg); }
.option-alias { font: var(--md-type-body-sm); color: var(--md-on-surface-variant); }
.option-caps { display: inline-flex; gap: 4px; }
.cap {
  padding: 2px 6px; border-radius: var(--md-shape-full); font: var(--md-type-label-sm);
  background: var(--md-surface-container-highest); color: var(--md-on-surface-variant); opacity: 0.5;
}
.cap.is-ok { background: var(--md-primary-container); color: var(--md-on-primary-container); opacity: 1; }
.alias-dialog {
  width: min(360px, 90vw); padding: 18px; border: 1px solid var(--md-card-border);
  border-radius: 16px; background: var(--md-surface-container-high); color: var(--md-on-surface);
  box-shadow: var(--md-elev-4);
}
.alias-dialog::backdrop { background: color-mix(in srgb, var(--md-scrim) 32%, transparent); }
.alias-dialog form { display: flex; flex-direction: column; gap: 12px; }
.alias-dialog h3 { margin: 0; font: var(--md-type-title-md); }
.alias-dialog input {
  width: 100%; padding: 10px 12px; border: 1px solid var(--md-outline-variant);
  border-radius: var(--md-shape-sm); background: var(--md-surface-container-lowest);
  color: var(--md-on-surface); font: var(--md-type-body-md); box-sizing: border-box;
}
.alias-name { margin: 0; color: var(--md-on-surface-variant); font: var(--md-type-body-sm); }
.alias-actions { display: flex; justify-content: flex-end; gap: 8px; }
.alias-actions button {
  padding: 8px 16px; border: 0; border-radius: var(--md-shape-full);
  font: var(--md-type-label-md); cursor: pointer;
}
.alias-actions .ghost { background: transparent; color: var(--md-primary); }
.alias-actions .primary { background: var(--md-primary); color: var(--md-on-primary); }
.session-dropdown { transform-origin: top; }
.session-pop-enter-active, .session-pop-leave-active {
  transition: transform 210ms var(--md-spring-spatial), opacity 150ms var(--md-ease-standard);
}
.session-pop-enter-from, .session-pop-leave-to { opacity: 0; transform: translateY(-6px) scaleY(.9); }
</style>
