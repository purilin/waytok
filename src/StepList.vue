<script setup>
import { computed, nextTick, onMounted, onUnmounted, ref } from 'vue'
import {
  BookmarkPlus,
  RotateCcw,
  ArrowUp,
  ArrowDown,
  Copy,
  X,
  Plus,
  GitBranch,
  Hourglass,
  Repeat,
  MousePointer2,
  Keyboard,
  Type,
  Timer,
  Terminal,
  Eye,
  ChevronDown,
  GripVertical,
} from 'lucide-vue-next'
import { actions, action, cloneStep, triggerLabel, MAX_ACTION_DEPTH } from './tasks'
import { useCollapseHooks, useFlipLeaveHook } from './motion'
import TriggerFields from './TriggerFields.vue'
import MouseActionFields from './MouseActionFields.vue'
import ContextMenu from './ContextMenu.vue'
import BlockLibrary from './BlockLibrary.vue'
import KeyRecorder from './KeyRecorder.vue'

defineOptions({ name: 'StepList' })

const steps = defineModel({ required: true })

const props = defineProps({
  display: { type: String, default: '' },
  depth: { type: Number, default: 0 },
  disabled: { type: Boolean, default: false },
  activeTriggerObj: { type: Object, default: null },
  upstreamHit: { type: Boolean, default: false },
})

const emit = defineEmits(['pick-mouse', 'error', 'preview-trigger', 'select-trigger'])

const BLOCK_KINDS = ['ifDetected', 'waitUntil', 'repeat']
const LEAF_KINDS = ['mouse', 'key', 'text', 'wait', 'command', 'restart']

const WAIT_PRESETS = [
  { ms: 100, label: '100ms' },
  { ms: 250, label: '250ms' },
  { ms: 500, label: '500ms' },
  { ms: 1000, label: '1s' },
  { ms: 3000, label: '3s' },
]

const TIMEOUT_PRESETS = [
  { ms: 3000, label: '3s' },
  { ms: 10000, label: '10s' },
  { ms: 30000, label: '30s' },
  { ms: 0, label: '无限' },
]

const POLL_PRESETS = [
  { ms: 16, label: '16ms' },
  { ms: 33, label: '33ms' },
  { ms: 100, label: '100ms' },
  { ms: 250, label: '250ms' },
  { ms: 500, label: '500ms' },
]

const icons = {
  ifDetected: GitBranch,
  waitUntil: Hourglass,
  repeat: Repeat,
  restart: RotateCcw,
  mouse: MousePointer2,
  key: Keyboard,
  text: Type,
  wait: Timer,
  command: Terminal,
}

const stepMenu = ref(null)
const library = ref(null)
const headers = new WeakMap()
const branches = [new WeakMap(), new WeakMap()]

function openMenu(event, step, index) {
  if (event.target.closest('textarea, input:not(.step-name)')) return
  event.preventDefault()
  if (props.disabled) return
  stepMenu.value.open(event, [
    { label: '复制步骤', action: () => duplicate(index) },
    { label: '改名', action: () => headers.get(step)?.querySelector('.step-name').select() },
    { label: '保存为预制块', action: () => library.value.open(step) },
    { label: '删除步骤', action: () => remove(index), danger: true },
  ])
}

async function locate([index, branch, ...rest]) {
  const step = steps.value[index]
  if (!step) return
  const expanding = collapsedBlocks.value.delete(stepId(step))
  await nextTick()
  const header = headers.get(step)
  if (expanding) {
    const panel = header?.nextElementSibling
    await Promise.allSettled((panel?.getAnimations?.() || []).map(animation => animation.finished))
  }
  if (rest.length) return branches[branch]?.get(step)?.locate(rest)
  header?.scrollIntoView({ block: 'center', behavior: 'smooth' })
  header?.animate([{ background: 'var(--md-primary-container)' }, { background: 'transparent' }], 1600)
}

defineExpose({ locate })

const menu = ref(false)
const addBarRef = ref(null)
const expandedElse = ref(new Set())
const expandedTimeout = ref(new Set())
const collapsedBlocks = ref(new Set())

const collapseHooks = useCollapseHooks(260)
const onFlipBeforeLeave = useFlipLeaveHook()

// Local drag-and-drop state scoped to this StepList instance
const listInstanceId = crypto.randomUUID()
const draggingIndex = ref(-1)
const dragOverIndex = ref(-1)

const ids = new WeakMap()
function stepId(step) {
  if (!ids.has(step)) ids.set(step, crypto.randomUUID())
  return ids.get(step)
}

function isBlock(kind) {
  return BLOCK_KINDS.includes(kind)
}

function isTriggerActive(step) {
  return Boolean(props.activeTriggerObj && step?.trigger && step.trigger === props.activeTriggerObj)
}

function isCollapsed(step) {
  return collapsedBlocks.value.has(stepId(step))
}

function toggleCollapse(step) {
  const key = stepId(step)
  const next = new Set(collapsedBlocks.value)
  if (next.has(key)) next.delete(key)
  else next.add(key)
  collapsedBlocks.value = next
}

function formatIndex(i) {
  return String(i + 1).padStart(2, '0')
}

function formatDurationHint(ms) {
  const n = Number(ms)
  if (!Number.isFinite(n) || n < 0) return ''
  if (n === 0) return '0 秒'
  if (n < 1000) return `${(n / 1000).toFixed(2).replace(/0$/, '')} 秒`
  return `${(n / 1000).toFixed(n % 1000 === 0 ? 0 : 1)} 秒`
}

function triggerDetailSummary(trig) {
  if (!trig) return '条件'
  const base = triggerLabel(trig.kind)
  if (trig.kind === 'template' || trig.kind === 'yolo') {
    const raw = (trig.path || '').trim()
    if (raw) {
      const parts = raw.split(/[\\/]/)
      return `${base} · ${parts[parts.length - 1]}`
    }
    return `${base} · 未选文件`
  }
  if (trig.kind === 'color' && trig.hex) {
    return `${base} · ${trig.hex}`
  }
  if (trig.kind === 'point') {
    return `${base} · (${trig.x ?? 0}, ${trig.y ?? 0})`
  }
  return base
}

function blockSummary(step) {
  if (step.kind === 'ifDetected') {
    const tDesc = triggerDetailSummary(step.trigger)
    const thenCount = step.then?.length || 0
    const elseCount = step.otherwise?.length || 0
    return elseCount > 0
      ? `${tDesc} · 命中 ${thenCount} / 未命中 ${elseCount} 步`
      : `${tDesc} · 命中 ${thenCount} 步`
  }
  if (step.kind === 'waitUntil') {
    const tDesc = triggerDetailSummary(step.trigger)
    const timeoutText = step.timeout ? `超时 ${formatDurationHint(step.timeout)}` : '无限等待'
    return `${tDesc} · ${timeoutText} · ${step.then?.length || 0} 步`
  }
  if (step.kind === 'repeat') {
    return `重复 ${step.times} 次 · ${step.steps?.length || 0} 步`
  }
  return ''
}

function stepHasUpstreamHit(index) {
  if (props.upstreamHit) return true
  const list = steps.value || []
  for (let j = 0; j < index && j < list.length; j++) {
    const kind = list[j]?.kind
    if (kind === 'ifDetected' || kind === 'waitUntil') return true
  }
  return false
}

const nextStepHasUpstreamHit = computed(() => stepHasUpstreamHit((steps.value || []).length))

function move(index, delta) {
  const target = index + delta
  if (target < 0 || target >= steps.value.length) return
  const [item] = steps.value.splice(index, 1)
  steps.value.splice(target, 0, item)
}

function duplicate(index) {
  const copy = cloneStep(steps.value[index])
  steps.value.splice(index + 1, 0, copy)
}

function remove(index) {
  steps.value.splice(index, 1)
}

function addStep(kind) {
  if (kind === 'mouse') {
    steps.value.push(action('mouse', { target: nextStepHasUpstreamHit.value ? 'hit' : 'current' }))
  } else {
    steps.value.push(action(kind))
  }
  menu.value = false
}

function showElse(step) {
  return (step.otherwise?.length || 0) > 0 || expandedElse.value.has(stepId(step))
}

function toggleElse(step, open) {
  const key = stepId(step)
  const next = new Set(expandedElse.value)
  if (open) next.add(key)
  else next.delete(key)
  expandedElse.value = next
}

function showTimeout(step) {
  return (step.onTimeout?.length || 0) > 0 || expandedTimeout.value.has(stepId(step))
}

function toggleTimeout(step, open) {
  const key = stepId(step)
  const next = new Set(expandedTimeout.value)
  if (open) next.add(key)
  else next.delete(key)
  expandedTimeout.value = next
}

function onBlockPreview(step, payload) {
  emit('preview-trigger', {
    trigger: step.trigger,
    mode: payload.mode,
    step,
  })
}

function onBlockFocus(step) {
  if (step?.trigger) {
    emit('select-trigger', step.trigger)
  }
}

// HTML5 Drag-and-Drop Reorder within the same StepList
function onDragStart(e, index) {
  if (props.disabled) {
    e.preventDefault()
    return
  }
  draggingIndex.value = index
  if (e.dataTransfer) {
    e.dataTransfer.effectAllowed = 'move'
    e.dataTransfer.setData('application/x-waytok-step', `${listInstanceId}:${index}`)
  }
}

function onDragOver(e, index) {
  if (draggingIndex.value < 0 || draggingIndex.value === index) return
  e.preventDefault()
  if (e.dataTransfer) e.dataTransfer.dropEffect = 'move'
  dragOverIndex.value = index
}

function onDrop(e, index) {
  if (draggingIndex.value < 0) return
  e.preventDefault()
  const from = draggingIndex.value
  draggingIndex.value = -1
  dragOverIndex.value = -1
  if (from === index || from < 0 || index < 0 || index >= steps.value.length) return
  const [item] = steps.value.splice(from, 1)
  steps.value.splice(index, 0, item)
}

function onDragEnd() {
  draggingIndex.value = -1
  dragOverIndex.value = -1
}

function onDocumentPointerDown(e) {
  if (menu.value && addBarRef.value && !addBarRef.value.contains(e.target)) {
    menu.value = false
  }
}

function onWindowKeydown(e) {
  if (e.key === 'Escape' && menu.value) {
    menu.value = false
  }
}

onMounted(() => {
  window.addEventListener('pointerdown', onDocumentPointerDown)
  window.addEventListener('keydown', onWindowKeydown)
})

onUnmounted(() => {
  window.removeEventListener('pointerdown', onDocumentPointerDown)
  window.removeEventListener('keydown', onWindowKeydown)
})
</script>

<template>
  <div class="step-list-root" :class="{ 'is-nested': depth > 0 }">
    <ContextMenu ref="stepMenu" />
    <BlockLibrary ref="library" :steps="steps" :disabled="disabled" :depth="depth"
      @error="$emit('error', $event)" @insert="steps.push(...$event)" />
    <TransitionGroup
      name="step-list"
      tag="div"
      class="step-list"
      :class="{ 'has-rail': steps.length > 0 }"
      @before-leave="onFlipBeforeLeave"
    >
      <div
        v-for="(step, i) in steps"
        :key="stepId(step)"
        class="step-node-row step-node-stagger"
        :class="{
          'is-dragging': draggingIndex === i,
          'is-drag-over': dragOverIndex === i && draggingIndex !== i,
        }"
        :style="{ '--stagger-i': i }"
        @contextmenu.stop="openMenu($event, step, i)"
        @dragover="onDragOver($event, i)"
        @drop="onDrop($event, i)"
      >
        <div
          class="station-marker mono"
          :class="[`kind-${step.kind}`, { 'is-active': isTriggerActive(step) }]"
          aria-hidden="true"
        >
          {{ formatIndex(i) }}
        </div>

        <div
          :class="[
            isBlock(step.kind) ? `step-block kind-${step.kind}` : `step-card kind-${step.kind}`,
            {
              'is-preview-active': isTriggerActive(step),
              'is-collapsed': isBlock(step.kind) && isCollapsed(step),
            },
          ]"
          @pointerdown.stop="isBlock(step.kind) && onBlockFocus(step)"
          @focusin.stop="isBlock(step.kind) && onBlockFocus(step)"
        >
          <div class="step-head" :ref="el => headers.set(step, el)">
            <span
              class="step-grip"
              :draggable="!disabled"
              title="拖动调整顺序"
              @dragstart="onDragStart($event, i)"
              @dragend="onDragEnd"
            >
              <GripVertical />
            </span>

            <button
              v-if="isBlock(step.kind)"
              v-ripple.center
              type="button"
              class="icon step-collapse-btn"
              :title="isCollapsed(step) ? '展开流程块' : '折叠流程块'"
              :aria-expanded="!isCollapsed(step)"
              @click.stop="toggleCollapse(step)"
            >
              <ChevronDown
                class="collapse-chevron"
                :class="{ 'is-rotated': isCollapsed(step) }"
              />
            </button>

            <span class="step-kind-tile" :class="`kind-${step.kind}`" aria-hidden="true">
              <component :is="icons[step.kind]" />
            </span>

            <span class="step-title-group">
              <span class="step-kind-name">{{ actions[step.kind] || step.kind }}</span>
              <input class="step-name" v-model="step.name" placeholder="步骤名称" aria-label="步骤名称"
                :title="step.name || '命名步骤'" maxlength="80" :disabled="disabled" @keydown.enter.prevent="$event.target.blur()" />
              <span v-if="isBlock(step.kind)" class="step-summary-chip">
                {{ blockSummary(step) }}
              </span>
            </span>

            <span v-if="isTriggerActive(step)" class="branch-pill is-then preview-link-pill">
              <Eye class="mini-icon" />预览联动
            </span>

            <div class="step-controls">
              <button type="button" class="icon" title="保存为预制块" :disabled="disabled" @click="library.open(step)">
                <BookmarkPlus />
              </button>
              <button
                v-ripple.center
                type="button"
                class="icon"
                title="上移"
                :disabled="disabled || i === 0"
                @click.stop="move(i, -1)"
              >
                <ArrowUp />
              </button>
              <button
                v-ripple.center
                type="button"
                class="icon"
                title="下移"
                :disabled="disabled || i === steps.length - 1"
                @click.stop="move(i, 1)"
              >
                <ArrowDown />
              </button>
              <button
                v-ripple.center
                type="button"
                class="icon"
                title="复制步骤"
                :disabled="disabled"
                @click.stop="duplicate(i)"
              >
                <Copy />
              </button>
              <button
                v-ripple.center
                type="button"
                class="icon"
                title="移除步骤"
                :disabled="disabled"
                @click.stop="remove(i)"
              >
                <X />
              </button>
            </div>
          </div>

          <!-- Block: ifDetected -->
          <Transition v-if="step.kind === 'ifDetected'" v-bind="collapseHooks">
            <div v-if="!isCollapsed(step)" class="block-collapse-wrap">
              <div class="block-trigger-box">
                <TriggerFields
                  v-model="step.trigger"
                  :display="display"
                  :disabled="disabled"
                  compact
                  @error="$emit('error', $event)"
                  @open-preview="onBlockPreview(step, $event)"
                />
                <label v-if="step.trigger?.kind !== 'point'" class="line">
                  <input
                    type="checkbox"
                    class="md-checkbox"
                    v-model="step.edge"
                    :disabled="disabled"
                  />
                  目标消失后再次出现才触发
                </label>
              </div>
              <div class="block-body">
                <div class="branch-section branch-then">
                  <div class="branch-header">
                    <span class="branch-pill is-then">命中后执行 · {{ step.then.length }} 步</span>
                  </div>
                  <StepList
                    :ref="el => branches[0].set(step, el)"
                    @pick-mouse="$emit('pick-mouse', $event)"
                    v-model="step.then"
                    :display="display"
                    :depth="depth + 1"
                    :disabled="disabled"
                    :active-trigger-obj="activeTriggerObj"
                    :upstream-hit="true"
                    @error="$emit('error', $event)"
                    @preview-trigger="$emit('preview-trigger', $event)"
                    @select-trigger="$emit('select-trigger', $event)"
                  />
                </div>

                <Transition v-bind="collapseHooks">
                  <div v-if="showElse(step)" class="branch-section branch-else">
                    <div class="branch-header">
                      <span class="branch-pill is-else">未命中时执行 · {{ step.otherwise.length }} 步</span>
                      <button
                        v-if="!step.otherwise.length"
                        v-ripple
                        type="button"
                        class="sm"
                        :disabled="disabled"
                        @click="toggleElse(step, false)"
                      >
                        收起
                      </button>
                    </div>
                    <StepList
                      :ref="el => branches[1].set(step, el)"
                      @pick-mouse="$emit('pick-mouse', $event)"
                      v-model="step.otherwise"
                      :display="display"
                      :depth="depth + 1"
                      :disabled="disabled"
                      :active-trigger-obj="activeTriggerObj"
                      :upstream-hit="stepHasUpstreamHit(i)"
                      @error="$emit('error', $event)"
                      @preview-trigger="$emit('preview-trigger', $event)"
                      @select-trigger="$emit('select-trigger', $event)"
                    />
                  </div>
                </Transition>
                <div v-if="!showElse(step)" class="branch-toggle-row">
                  <button
                    v-ripple
                    type="button"
                    class="outline sm"
                    :disabled="disabled"
                    @click="toggleElse(step, true)"
                  >
                    <Plus />添加未命中分支
                  </button>
                </div>
              </div>
            </div>
          </Transition>

          <!-- Block: waitUntil -->
          <Transition v-else-if="step.kind === 'waitUntil'" v-bind="collapseHooks">
            <div v-if="!isCollapsed(step)" class="block-collapse-wrap">
              <div class="block-trigger-box">
                <TriggerFields
                  v-model="step.trigger"
                  :display="display"
                  :disabled="disabled"
                  compact
                  @error="$emit('error', $event)"
                  @open-preview="onBlockPreview(step, $event)"
                />
                <div class="row">
                  <div class="preset-input-group">
                    <label>
                      超时时间 (ms, 0=无限)
                      <input
                        type="number"
                        required
                        min="0"
                        max="3600000"
                        class="mono"
                        v-model.number="step.timeout"
                        :disabled="disabled"
                      />
                    </label>
                    <div class="quick-mini-chips" role="group" aria-label="超时时间预设">
                      <button
                        v-for="p in TIMEOUT_PRESETS"
                        :key="p.ms"
                        v-ripple
                        type="button"
                        class="mini-chip mono"
                        :class="{ active: step.timeout === p.ms }"
                        :disabled="disabled"
                        @click="step.timeout = p.ms"
                      >
                        {{ p.label }}
                      </button>
                    </div>
                  </div>

                  <div class="preset-input-group">
                    <label>
                      轮询间隔 (ms)
                      <input
                        type="number"
                        required
                        min="16"
                        max="60000"
                        class="mono"
                        v-model.number="step.interval"
                        :disabled="disabled"
                      />
                    </label>
                    <div class="quick-mini-chips" role="group" aria-label="轮询间隔预设">
                      <button
                        v-for="p in POLL_PRESETS"
                        :key="p.ms"
                        v-ripple
                        type="button"
                        class="mini-chip mono"
                        :class="{ active: step.interval === p.ms }"
                        :disabled="disabled"
                        @click="step.interval = p.ms"
                      >
                        {{ p.label }}
                      </button>
                    </div>
                  </div>
                </div>
              </div>
              <div class="block-body">
                <div class="branch-section branch-then">
                  <div class="branch-header">
                    <span class="branch-pill is-then">出现后执行 · {{ step.then.length }} 步</span>
                  </div>
                  <StepList
                    :ref="el => branches[0].set(step, el)"
                    @pick-mouse="$emit('pick-mouse', $event)"
                    v-model="step.then"
                    :display="display"
                    :depth="depth + 1"
                    :disabled="disabled"
                    :active-trigger-obj="activeTriggerObj"
                    :upstream-hit="true"
                    @error="$emit('error', $event)"
                    @preview-trigger="$emit('preview-trigger', $event)"
                    @select-trigger="$emit('select-trigger', $event)"
                  />
                </div>

                <Transition v-bind="collapseHooks">
                  <div v-if="showTimeout(step)" class="branch-section branch-timeout">
                    <div class="branch-header">
                      <span class="branch-pill is-timeout">
                        超时后执行 · {{ (step.onTimeout || []).length }} 步
                      </span>
                      <button
                        v-if="!(step.onTimeout && step.onTimeout.length)"
                        v-ripple
                        type="button"
                        class="sm"
                        :disabled="disabled"
                        @click="toggleTimeout(step, false)"
                      >
                        收起
                      </button>
                    </div>
                    <StepList
                      :ref="el => branches[1].set(step, el)"
                      @pick-mouse="$emit('pick-mouse', $event)"
                      v-model="step.onTimeout"
                      :display="display"
                      :depth="depth + 1"
                      :disabled="disabled"
                      :active-trigger-obj="activeTriggerObj"
                      :upstream-hit="stepHasUpstreamHit(i)"
                      @error="$emit('error', $event)"
                      @preview-trigger="$emit('preview-trigger', $event)"
                      @select-trigger="$emit('select-trigger', $event)"
                    />
                  </div>
                </Transition>
                <div v-if="!showTimeout(step)" class="branch-toggle-row">
                  <button
                    v-ripple
                    type="button"
                    class="outline sm"
                    :disabled="disabled"
                    @click="toggleTimeout(step, true)"
                  >
                    <Plus />添加超时分支
                  </button>
                </div>
              </div>
            </div>
          </Transition>

          <!-- Block: repeat -->
          <Transition v-else-if="step.kind === 'repeat'" v-bind="collapseHooks">
            <div v-if="!isCollapsed(step)" class="block-collapse-wrap">
              <div class="row">
                <label>
                  重复次数 (1–10000)
                  <input
                    type="number"
                    required
                    min="1"
                    max="10000"
                    class="mono"
                    v-model.number="step.times"
                    :disabled="disabled"
                  />
                </label>
              </div>
              <div class="block-body">
                <div class="branch-section branch-repeat">
                  <div class="branch-header">
                    <span class="branch-pill is-repeat">循环体 · {{ step.steps.length }} 步</span>
                  </div>
                  <StepList
                    :ref="el => branches[0].set(step, el)"
                    @pick-mouse="$emit('pick-mouse', $event)"
                    v-model="step.steps"
                    :display="display"
                    :depth="depth + 1"
                    :disabled="disabled"
                    :active-trigger-obj="activeTriggerObj"
                    :upstream-hit="stepHasUpstreamHit(i)"
                    @error="$emit('error', $event)"
                    @preview-trigger="$emit('preview-trigger', $event)"
                    @select-trigger="$emit('select-trigger', $event)"
                  />
                </div>
              </div>
            </div>
          </Transition>

          <!-- Leaf: mouse -->
          <template v-else-if="step.kind === 'mouse'">
            <MouseActionFields
              v-model="steps[i]"
              :disabled="disabled"
              @pick-mouse="$emit('pick-mouse', $event)"
              :has-upstream-hit="stepHasUpstreamHit(i)"
            />
          </template>

          <!-- Leaf: key -->
          <template v-else-if="step.kind === 'key'">
            <KeyRecorder v-model="step.chord" :disabled="disabled" />
          </template>

          <!-- Leaf: text -->
          <label v-else-if="step.kind === 'text'">
            文本
            <textarea
              required
              v-model="step.text"
              placeholder="输入要键入的文字"
              :disabled="disabled"
            ></textarea>
          </label>

          <!-- Leaf: wait -->
          <div v-else-if="step.kind === 'wait'" class="wait-step-fields">
            <div class="wait-input-row">
              <label class="spacer">
                等待时长（毫秒）
                <input
                  type="number"
                  min="0"
                  max="3600000"
                  required
                  class="mono"
                  v-model.number="step.ms"
                  :disabled="disabled"
                />
              </label>
              <span class="wait-human-pill mono">{{ formatDurationHint(step.ms) }}</span>
            </div>
            <div class="quick-mini-chips" role="group" aria-label="等待时长预设">
              <button
                v-for="p in WAIT_PRESETS"
                :key="p.ms"
                v-ripple
                type="button"
                class="mini-chip mono"
                :class="{ active: step.ms === p.ms }"
                :disabled="disabled"
                @click="step.ms = p.ms"
              >
                {{ p.label }}
              </button>
            </div>
          </div>

          <small v-else-if="step.kind === 'restart'">
            跳出所有循环与分支，跳过剩余步骤，从任务入口重新检测。本轮不计完成次数。
          </small>

          <!-- Leaf: command -->
          <label v-else-if="step.kind === 'command'">
            Shell 命令
            <textarea
              required
              spellcheck="false"
              class="mono"
              v-model="step.script"
              placeholder='notify-send "命中 $WAYTOK_X, $WAYTOK_Y"'
              :disabled="disabled"
            ></textarea>
            <small>以当前用户身份执行，仅使用你信任的命令。</small>
          </label>
        </div>
      </div>
    </TransitionGroup>

    <small v-if="!steps.length" class="step-empty">
      {{ depth === 0 ? '还没有执行步骤，点击下方按钮添加触发块或动作。' : '当前分支暂无步骤。' }}
    </small>

    <div ref="addBarRef" class="add-step-bar">
      <div class="add-step-row">
        <button
          v-ripple
          type="button"
          :class="depth === 0 ? 'tonal' : 'outline sm'"
          class="add-step-main-btn"
          :disabled="disabled"
          @click="menu = !menu"
        >
          <Plus />{{ depth === 0 ? '添加步骤' : '添加子步骤' }}
        </button>

        <button type="button" class="outline sm" :disabled="disabled" @click="menu = false; library.open()">
          <BookmarkPlus />预制块
        </button>
        <div class="quick-add-strip" role="group" aria-label="快速添加">
          <button
            v-ripple
            type="button"
            class="quick-add-chip"
            :disabled="disabled"
            @click="addStep('mouse')"
          >
            + 鼠标
          </button>
          <button
            v-ripple
            type="button"
            class="quick-add-chip"
            :disabled="disabled"
            @click="addStep('wait')"
          >
            + 等待
          </button>
          <button
            v-if="depth < MAX_ACTION_DEPTH - 1"
            v-ripple
            type="button"
            class="quick-add-chip"
            :disabled="disabled"
            @click="addStep('waitUntil')"
          >
            + 等待触发块
          </button>
        </div>
      </div>

      <Transition name="pop">
        <div v-if="menu" class="add-step-menu">
          <div v-if="depth < MAX_ACTION_DEPTH - 1">
            <div class="add-step-group-label">触发与流程块</div>
            <div class="choices">
              <button
                v-for="kind in BLOCK_KINDS"
                :key="kind"
                v-ripple
                type="button"
                class="tonal"
                :disabled="disabled"
                @click="addStep(kind)"
              >
                <component :is="icons[kind]" />{{ actions[kind] }}
              </button>
            </div>
          </div>
          <div>
            <div class="add-step-group-label">执行动作</div>
            <div class="choices">
              <button
                v-for="kind in LEAF_KINDS"
                :key="kind"
                v-ripple
                type="button"
                :disabled="disabled"
                @click="addStep(kind)"
              >
                <component :is="icons[kind]" />{{ actions[kind] }}
              </button>
            </div>
          </div>
        </div>
      </Transition>
    </div>
  </div>
</template>

<style scoped>
.step-head { flex-wrap: wrap; }
.step-title-group { flex: 1 1 160px; }
.step-head .step-name {
  min-width: 80px;
  max-width: 180px;
  flex: 1 1 100px;
  min-height: 28px;
  padding: 3px 8px;
  font: var(--md-type-label-md);
}
.step-name:placeholder-shown:not(:focus) { background: transparent; }
</style>
