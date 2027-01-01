<script setup>
import { computed, nextTick, ref, watch } from 'vue'
import { Activity, ArrowRight, Check, ChevronDown, GitBranch, Hourglass, Keyboard, ListTree, MousePointer2, Repeat, RotateCcw, Terminal, Timer, Type } from 'lucide-vue-next'
import { actions } from './tasks'
import { prefersReducedMotion } from './motion'

const props = defineProps({
  steps: { type: Array, default: () => [] },
  activeStep: { type: Array, default: () => [] },
  completedSteps: { type: Array, default: () => [] },
  running: { type: Boolean, default: false },
})
const emit = defineEmits(['locate'])

const icons = {
  ifDetected: GitBranch, waitUntil: Hourglass, repeat: Repeat, mouse: MousePointer2,
  key: Keyboard, text: Type, wait: Timer, command: Terminal, restart: RotateCcw,
}
const open = ref(Boolean(props.running))
const scrollRef = ref(null)
const activeKey = computed(() => (Array.isArray(props.activeStep) ? props.activeStep.join('.') : ''))
const completedKeys = computed(() => {
  const keys = new Set()
  if (!Array.isArray(props.completedSteps)) return keys
  for (const entry of props.completedSteps) if (Array.isArray(entry)) keys.add(entry.join('.'))
  return keys
})

function summary(step) {
  const custom = typeof step?.name === 'string' ? step.name.trim() : ''
  if (custom) return custom
  if (!step) return '步骤'
  if (step.kind === 'wait') return `${Number(step.ms) || 0}ms`
  if (step.kind === 'repeat') return `循环 ${step.times ?? 3} 次`
  if (step.kind === 'restart') return '从头开始'
  if (step.kind === 'mouse') {
    const labels = { left: '左键点击', middle: '中键点击', right: '右键点击', move: '移动' }
    const text = labels[step.button || 'left'] || '点击'
    return step.target === 'current' ? `${text}（原地）` : text
  }
  if (step.kind === 'key') return step.chord ? String(step.chord) : actions.key
  if (step.kind === 'text') return String(step.text ?? '').trim() || actions.text
  if (step.kind === 'command') {
    const line = String(step.script ?? '').split(/\r?\n/).map((v) => v.trim()).find(Boolean)
    return line || actions.command
  }
  return actions[step.kind] || step.kind || '步骤'
}

function collect(list, base, marker, rows) {
  if (!Array.isArray(list)) return
  list.forEach((step, index) => {
    const path = [...base, index]
    const key = path.join('.')
    rows.push({
      step, path, key, marker: index === 0 ? marker : '', summary: summary(step),
      kind: actions[step?.kind] || step?.kind || '步骤', icon: icons[step?.kind] || Activity,
      active: key === activeKey.value, completed: completedKeys.value.has(key),
    })
    if (step?.kind === 'ifDetected') {
      collect(step.then, [...path, 0], '命中', rows)
      collect(step.otherwise, [...path, 1], '未命中', rows)
    } else if (step?.kind === 'waitUntil') {
      collect(step.then, [...path, 0], '命中', rows)
      collect(Array.isArray(step.onTimeout) ? step.onTimeout : step.on_timeout, [...path, 1], '超时', rows)
    } else if (step?.kind === 'repeat') {
      collect(step.steps, [...path, 0], '循环', rows)
    }
  })
}

const nodes = computed(() => {
  const rows = []
  collect(Array.isArray(props.steps) ? props.steps : [], [], '', rows)
  return rows
})

function scrollToActive(key) {
  const scroller = scrollRef.value
  if (!scroller || !key) return
  const target = [...scroller.querySelectorAll('[data-key]')].find((el) => el.dataset.key === key)
  if (!target) return
  const s = scroller.getBoundingClientRect(), t = target.getBoundingClientRect()
  const left = scroller.scrollLeft + t.left - s.left - (scroller.clientWidth - t.width) / 2
  scroller.scrollTo({ left: Math.max(0, left), behavior: prefersReducedMotion() ? 'auto' : 'smooth' })
}

watch(() => props.running, (value) => { if (value) open.value = true })
watch(activeKey, (key) => {
  if (open.value && key) nextTick(() => scrollToActive(key))
}, { flush: 'post' })
watch(open, (value) => { if (value && activeKey.value) nextTick(() => scrollToActive(activeKey.value)) })
</script>

<template>
  <div class="flow-mini-map" :class="{ 'is-open': open }">
    <div class="head">
      <span class="head-icon" aria-hidden="true"><ListTree /></span>
      <span class="flow-title">流程概览</span>
      <span class="count">{{ nodes.length }} 个节点</span>
      <button type="button" class="toggle" :class="{ 'is-flipped': !open }" :aria-expanded="open" aria-label="切换流程概览" @click="open = !open">
        <ChevronDown />
      </button>
    </div>
    <div v-if="open" class="body">
      <div v-if="!nodes.length" class="empty">暂无步骤</div>
      <div v-else ref="scrollRef" class="scroll">
        <div class="track">
          <template v-for="(node, index) in nodes" :key="node.key">
            <ArrowRight v-if="index > 0" class="arrow" aria-hidden="true" />
            <span v-if="node.marker" class="marker">{{ node.marker }}</span>
            <button type="button" class="flow-node" :class="{ 'is-active': node.active, 'is-completed': node.completed }" :data-key="node.key" :aria-current="node.active ? 'step' : undefined" @click="emit('locate', node.path)">
              <span class="kind-icon" aria-hidden="true"><component :is="node.icon" /></span>
              <span class="copy">
                <span class="kind">{{ node.kind }}</span>
                <span class="summary">{{ node.summary }}</span>
              </span>
              <span v-if="node.completed" class="check" aria-label="已完成"><Check /></span>
            </button>
          </template>
        </div>
      </div>
    </div>
  </div>
</template>

<style scoped>
.flow-mini-map {
  --flow-bg: var(--md-card-surface, var(--md-surface-container-lowest));
  --flow-border: var(--md-card-border, color-mix(in srgb, var(--md-outline-variant) 55%, transparent));
  display: flex; flex-direction: column; min-width: 0;
  overflow: hidden; flex-shrink: 0; margin-bottom: 12px; color: var(--md-on-surface);
  border: 1px solid var(--flow-border); border-radius: var(--md-shape-lg, 16px);
  background: var(--flow-bg); box-shadow: var(--md-elev-1); }
.head {
  display: flex; align-items: center; gap: 8px;
  min-width: 0; padding: 8px 10px;
  background: var(--md-surface-container-low, var(--md-surface-container)); }
.flow-mini-map.is-open .head { border-bottom: 1px solid color-mix(in srgb, var(--md-outline-variant) 45%, transparent); }
.head-icon {
  display: grid; place-items: center; width: 28px;
  height: 28px; flex-shrink: 0; border-radius: 9px;
  background: var(--md-primary-container); color: var(--md-on-primary-container); }
.head-icon svg { width: 15px; height: 15px; }
.flow-title { font: var(--md-type-label-lg); color: var(--md-on-surface); white-space: nowrap; }
.count { font: var(--md-type-label-sm); color: var(--md-on-surface-variant); white-space: nowrap; }
.toggle {
  display: grid; place-items: center; width: 28px;
  height: 28px; margin-left: auto; padding: 0;
  border: 0; border-radius: var(--md-shape-full); background: transparent;
  color: var(--md-on-surface-variant); cursor: pointer; }
.toggle:hover { background: color-mix(in srgb, var(--md-on-surface) 8%, transparent); }
.toggle:focus-visible { outline: 2px solid var(--md-primary); outline-offset: 1px; }
.toggle svg { width: 16px; height: 16px; transition: transform var(--md-dur-medium1) var(--md-ease-emphasized); }
.toggle.is-flipped svg { transform: rotate(-90deg); }
.empty {
  padding: 16px; text-align: center;
  background: var(--md-surface-container-low, var(--md-surface-container));
  color: var(--md-on-surface-variant); font: var(--md-type-body-sm); }
.scroll {
  padding: 14px; overflow-x: auto; overflow-y: hidden;
  overscroll-behavior: contain; scrollbar-width: thin;
  background: var(--md-surface-container-low, var(--md-surface-container)); }
.track {
  display: flex; align-items: center; gap: 8px;
  width: max-content; min-width: 100%; padding: 2px; }
.arrow {
  width: 16px; height: 16px; flex-shrink: 0;
  color: var(--md-outline); opacity: 0.7; stroke-width: 2; }
.marker {
  flex-shrink: 0; padding: 3px 8px; border-radius: var(--md-shape-full);
  background: var(--md-secondary-container); color: var(--md-on-secondary-container);
  font: var(--md-type-label-sm); white-space: nowrap; }
.flow-node {
  display: flex; align-items: center; gap: 8px;
  min-width: 120px; max-width: 220px; min-height: 44px;
  padding: 7px 10px; border: 1px solid var(--flow-border);
  border-radius: 13px; background: var(--flow-bg);
  color: var(--md-on-surface); font: inherit; text-align: left;
  box-shadow: var(--md-elev-1); cursor: pointer;
  transition: border-color var(--md-dur-short3) var(--md-ease-standard), background-color var(--md-dur-short3) var(--md-ease-standard), box-shadow var(--md-dur-short4) var(--md-ease-standard); }
.flow-node:hover { border-color: var(--md-outline); box-shadow: var(--md-elev-2); }
.flow-node:focus-visible { outline: 2px solid var(--md-primary); outline-offset: 2px; }
.kind-icon {
  display: inline-grid; place-items: center; width: 26px;
  height: 26px; flex-shrink: 0; border-radius: 8px;
  background: var(--md-surface-container); color: var(--md-on-surface-variant); }
.kind-icon svg { width: 14px; height: 14px; }
.copy { display: flex; flex-direction: column; min-width: 0;
  flex: 1 1 auto; }
.kind {
  font: var(--md-type-label-sm); color: var(--md-on-surface-variant);
  white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
.summary {
  font: var(--md-type-label-md); color: var(--md-on-surface);
  white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
.check {
  display: inline-grid; place-items: center; width: 18px;
  height: 18px; flex-shrink: 0; border-radius: 50%;
  background: color-mix(in srgb, var(--status-ok, var(--md-primary)) 13%, transparent);
  color: color-mix(in srgb, var(--status-ok, var(--md-primary)) 72%, var(--md-on-surface-variant));
  opacity: 0.75; }
.check svg { width: 11px; height: 11px; }
.flow-node.is-completed { background: color-mix(in srgb, var(--md-primary) 4%, var(--flow-bg)); }
.flow-node.is-active {
  z-index: 1; border-color: var(--md-primary);
  background: var(--md-primary-container); color: var(--md-on-primary-container);
  animation: flow-node-breathe 1.8s ease-in-out infinite; }
.flow-node.is-active .kind, .flow-node.is-active .summary { color: var(--md-on-primary-container); }
@keyframes flow-node-breathe {
  0%, 100% { box-shadow: 0 0 0 1px color-mix(in srgb, var(--md-primary) 42%, transparent), var(--md-elev-1); }
  50% { box-shadow: 0 0 0 4px color-mix(in srgb, var(--md-primary) 16%, transparent), var(--md-elev-2); } }
@media (prefers-reduced-motion: reduce) {
  .flow-node.is-active { animation: none; }
  .toggle svg, .flow-node { transition: none; } }
</style>
