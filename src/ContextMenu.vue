<script setup>
import { nextTick, onBeforeUnmount, ref } from 'vue'

const isOpen = ref(false)
const items = ref([])
const activeIndex = ref(-1)
const pos = ref({ x: 0, y: 0 })
const origin = ref({ x: 0, y: 0 })
const menuRef = ref(null)
let anchor = { x: 0, y: 0 }
const itemId = (index) => `ctx-item-${index}`

function open(event, list = []) {
  unbind()
  items.value = Array.isArray(list) ? list : []
  const x = Number(event?.clientX)
  const y = Number(event?.clientY)
  anchor = { x: Number.isFinite(x) ? x : 0, y: Number.isFinite(y) ? y : 0 }
  pos.value = { ...anchor }
  origin.value = { x: 0, y: 0 }
  activeIndex.value = items.value.findIndex((item) => item && !item.disabled)
  isOpen.value = true
  bind()
  nextTick(() => {
    const menu = menuRef.value
    if (!menu) return
    const margin = 8
    const cx = Math.max(margin, Math.min(anchor.x, innerWidth - menu.offsetWidth - margin))
    const cy = Math.max(margin, Math.min(anchor.y, innerHeight - menu.offsetHeight - margin))
    pos.value = { x: cx, y: cy }
    origin.value = { x: anchor.x - cx, y: anchor.y - cy }
    menu.focus({ preventScroll: true })
  })
}

function close() {
  if (!isOpen.value) return
  isOpen.value = false
  unbind()
  activeIndex.value = -1
}

function move(step) {
  const list = items.value
  if (!list.length) return
  let index = activeIndex.value
  for (let i = 0; i < list.length; i += 1) {
    index = (index + step + list.length) % list.length
    if (!list[index]?.disabled) { activeIndex.value = index; return }
  }
}

function activate(item) {
  if (!item || item.disabled) return
  close()
  item.action?.()
}

function onPointerDown(event) {
  if (!menuRef.value?.contains(event.target)) close()
}

function onResize() { close() }

function onKeydown(event) {
  if (!isOpen.value) return
  if (event.key === 'ArrowDown') { event.preventDefault(); move(1) }
  if (event.key === 'ArrowUp') { event.preventDefault(); move(-1) }
  if (event.key === 'Escape') { event.preventDefault(); close() }
  if (event.key === 'Enter') { event.preventDefault(); activate(items.value[activeIndex.value]) }
}

function bind() {
  document.addEventListener('pointerdown', onPointerDown, true)
  document.addEventListener('keydown', onKeydown, true)
  window.addEventListener('resize', onResize)
}

function unbind() {
  document.removeEventListener('pointerdown', onPointerDown, true)
  document.removeEventListener('keydown', onKeydown, true)
  window.removeEventListener('resize', onResize)
}

onBeforeUnmount(unbind)
defineExpose({ open })
</script>

<template>
  <Teleport to="body">
    <Transition name="ctx-pop">
      <div v-if="isOpen" ref="menuRef" class="ctx-menu" role="menu" tabindex="-1"
        :aria-activedescendant="activeIndex >= 0 ? itemId(activeIndex) : undefined"
        :style="{ left: `${pos.x}px`, top: `${pos.y}px`, transformOrigin: `${origin.x}px ${origin.y}px` }"
        @contextmenu.prevent>
        <button v-for="(item, index) in items" :id="itemId(index)" :key="index" type="button"
          class="ctx-item" role="menuitem" :disabled="Boolean(item.disabled)" :tabindex="-1"
          :class="{ 'is-active': index === activeIndex, 'is-danger': Boolean(item.danger) }"
          @mouseenter="!item.disabled && (activeIndex = index)" @click="activate(item)">
          {{ item.label }}
        </button>
      </div>
    </Transition>
  </Teleport>
</template>

<style scoped>
.ctx-menu {
  position: fixed; z-index: 1000; min-width: 160px;
  padding: 6px; border: 1px solid var(--md-card-border);
  border-radius: 16px; background: var(--md-surface-container-high);
  color: var(--md-on-surface); box-shadow: var(--md-elev-4);
  display: flex; flex-direction: column; gap: 2px;
  outline: none;
}
.ctx-item {
  display: flex; align-items: center; width: 100%;
  padding: 8px 12px; border: 0;
  border-radius: var(--md-shape-sm); background: transparent;
  color: inherit; font: var(--md-type-body-md); text-align: left;
  cursor: pointer; transition: background var(--md-dur-short2) var(--md-ease-standard);
}
.ctx-item:hover, .ctx-item.is-active {
  background: color-mix(in srgb, var(--md-primary) 10%, transparent);
}
.ctx-item.is-danger { color: var(--md-error); }
.ctx-item:disabled { opacity: 0.45; cursor: default; }
.ctx-pop-enter-active, .ctx-pop-leave-active {
  transition: opacity 200ms var(--md-spring-expressive), transform 200ms var(--md-spring-expressive);
}
.ctx-pop-enter-from, .ctx-pop-leave-to {
  opacity: 0; transform: scale(0.92);
}
</style>
