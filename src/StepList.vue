<script setup>
import { ref } from 'vue'
import {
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
} from 'lucide-vue-next'
import { actions, action, cloneStep, triggers } from './tasks'
import TriggerFields from './TriggerFields.vue'

defineOptions({ name: 'StepList' })

const steps = defineModel({ required: true })

const props = defineProps({
  display: { type: String, default: '' },
  depth: { type: Number, default: 0 },
  disabled: { type: Boolean, default: false },
  activeTriggerObj: { type: Object, default: null },
})

const emit = defineEmits(['error', 'preview-trigger'])

const BLOCK_KINDS = ['ifDetected', 'waitUntil', 'repeat']
const LEAF_KINDS = ['mouse', 'key', 'text', 'wait', 'command']

const icons = {
  ifDetected: GitBranch,
  waitUntil: Hourglass,
  repeat: Repeat,
  mouse: MousePointer2,
  key: Keyboard,
  text: Type,
  wait: Timer,
  command: Terminal,
}

const menu = ref(false)
const expandedElse = ref(new Set())
const expandedTimeout = ref(new Set())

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

function blockSummary(step) {
  if (step.kind === 'ifDetected') {
    const tName = triggers[step.trigger?.kind] || step.trigger?.kind || '条件'
    const thenCount = step.then?.length || 0
    return `${tName} · 命中 ${thenCount} 步`
  }
  if (step.kind === 'waitUntil') {
    const tName = triggers[step.trigger?.kind] || step.trigger?.kind || '条件'
    const timeoutText = step.timeout ? `超时 ${step.timeout}ms` : '无限等待'
    return `${tName} · ${timeoutText}`
  }
  if (step.kind === 'repeat') {
    return `重复 ${step.times} 次 · ${step.steps?.length || 0} 步`
  }
  return ''
}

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
  steps.value.push(action(kind))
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
</script>

<template>
  <div class="step-list-root">
    <TransitionGroup name="step-list" tag="div" class="step-list">
      <div
        v-for="(step, i) in steps"
        :key="stepId(step)"
        :class="[
          isBlock(step.kind) ? `step-block kind-${step.kind}` : 'step-card',
          { 'is-preview-active': isTriggerActive(step) },
        ]"
      >
        <div class="step-head">
          <span class="step-index">{{ i + 1 }}</span>
          <span class="step-badge">
            <component :is="icons[step.kind]" />
            {{ actions[step.kind] || step.kind }}
          </span>
          <span v-if="isBlock(step.kind)" class="branch-pill">
            {{ blockSummary(step) }}
          </span>
          <span v-if="isTriggerActive(step)" class="branch-pill is-then">
            <Eye class="mini-icon" />预览联动
          </span>
          <div class="step-controls">
            <button
              type="button"
              class="icon"
              title="上移"
              :disabled="disabled || i === 0"
              @click="move(i, -1)"
            >
              <ArrowUp />
            </button>
            <button
              type="button"
              class="icon"
              title="下移"
              :disabled="disabled || i === steps.length - 1"
              @click="move(i, 1)"
            >
              <ArrowDown />
            </button>
            <button
              type="button"
              class="icon"
              title="复制步骤"
              :disabled="disabled"
              @click="duplicate(i)"
            >
              <Copy />
            </button>
            <button
              type="button"
              class="icon"
              title="移除步骤"
              :disabled="disabled"
              @click="remove(i)"
            >
              <X />
            </button>
          </div>
        </div>

        <!-- Block: ifDetected -->
        <template v-if="step.kind === 'ifDetected'">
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
              <input type="checkbox" v-model="step.edge" :disabled="disabled" />
              目标消失后再次出现才触发
            </label>
          </div>
          <div class="block-body">
            <div class="branch-section">
              <div class="branch-header">
                <span class="branch-pill is-then">命中后执行 · {{ step.then.length }} 步</span>
              </div>
              <StepList
                v-model="step.then"
                :display="display"
                :depth="depth + 1"
                :disabled="disabled"
                :active-trigger-obj="activeTriggerObj"
                @error="$emit('error', $event)"
                @preview-trigger="$emit('preview-trigger', $event)"
              />
            </div>

            <div v-if="showElse(step)" class="branch-section">
              <div class="branch-header">
                <span class="branch-pill is-else">未命中时执行 · {{ step.otherwise.length }} 步</span>
                <button
                  v-if="!step.otherwise.length"
                  type="button"
                  class="sm"
                  :disabled="disabled"
                  @click="toggleElse(step, false)"
                >
                  收起
                </button>
              </div>
              <StepList
                v-model="step.otherwise"
                :display="display"
                :depth="depth + 1"
                :disabled="disabled"
                :active-trigger-obj="activeTriggerObj"
                @error="$emit('error', $event)"
                @preview-trigger="$emit('preview-trigger', $event)"
              />
            </div>
            <div v-else class="branch-toggle-row">
              <button
                type="button"
                class="outline sm"
                :disabled="disabled"
                @click="toggleElse(step, true)"
              >
                <Plus />添加未命中分支
              </button>
            </div>
          </div>
        </template>

        <!-- Block: waitUntil -->
        <template v-else-if="step.kind === 'waitUntil'">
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
              <label>
                超时时间 (ms, 0=无限)
                <input
                  type="number"
                  required
                  min="0"
                  max="3600000"
                  v-model.number="step.timeout"
                  :disabled="disabled"
                />
              </label>
              <label>
                轮询间隔 (ms)
                <input
                  type="number"
                  required
                  min="50"
                  max="60000"
                  v-model.number="step.interval"
                  :disabled="disabled"
                />
              </label>
            </div>
          </div>
          <div class="block-body">
            <div class="branch-section">
              <div class="branch-header">
                <span class="branch-pill is-then">出现后执行 · {{ step.then.length }} 步</span>
              </div>
              <StepList
                v-model="step.then"
                :display="display"
                :depth="depth + 1"
                :disabled="disabled"
                :active-trigger-obj="activeTriggerObj"
                @error="$emit('error', $event)"
                @preview-trigger="$emit('preview-trigger', $event)"
              />
            </div>

            <div v-if="showTimeout(step)" class="branch-section">
              <div class="branch-header">
                <span class="branch-pill is-timeout">
                  超时后执行 · {{ (step.onTimeout || []).length }} 步
                </span>
                <button
                  v-if="!(step.onTimeout && step.onTimeout.length)"
                  type="button"
                  class="sm"
                  :disabled="disabled"
                  @click="toggleTimeout(step, false)"
                >
                  收起
                </button>
              </div>
              <StepList
                v-model="step.onTimeout"
                :display="display"
                :depth="depth + 1"
                :disabled="disabled"
                :active-trigger-obj="activeTriggerObj"
                @error="$emit('error', $event)"
                @preview-trigger="$emit('preview-trigger', $event)"
              />
            </div>
            <div v-else class="branch-toggle-row">
              <button
                type="button"
                class="outline sm"
                :disabled="disabled"
                @click="toggleTimeout(step, true)"
              >
                <Plus />添加超时分支
              </button>
            </div>
          </div>
        </template>

        <!-- Block: repeat -->
        <template v-else-if="step.kind === 'repeat'">
          <div class="row">
            <label>
              重复次数 (1–10000)
              <input
                type="number"
                required
                min="1"
                max="10000"
                v-model.number="step.times"
                :disabled="disabled"
              />
            </label>
          </div>
          <div class="block-body">
            <div class="branch-section">
              <div class="branch-header">
                <span class="branch-pill">循环体 · {{ step.steps.length }} 步</span>
              </div>
              <StepList
                v-model="step.steps"
                :display="display"
                :depth="depth + 1"
                :disabled="disabled"
                :active-trigger-obj="activeTriggerObj"
                @error="$emit('error', $event)"
                @preview-trigger="$emit('preview-trigger', $event)"
              />
            </div>
          </div>
        </template>

        <!-- Leaf: mouse -->
        <template v-else-if="step.kind === 'mouse'">
          <select v-model="step.button" aria-label="鼠标操作" :disabled="disabled">
            <option value="left">左键单击</option>
            <option value="double">左键双击</option>
            <option value="right">右键单击</option>
            <option value="middle">中键单击</option>
            <option value="move">仅移动</option>
          </select>
          <details @vue:mounted="({ el }) => { el.open = !!(step.dx || step.dy) }">
            <summary>相对命中点偏移</summary>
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
          </details>
        </template>

        <!-- Leaf: key -->
        <label v-else-if="step.kind === 'key'">
          键名或组合键
          <input
            required
            v-model="step.chord"
            placeholder="ctrl+shift+s"
            :disabled="disabled"
          />
        </label>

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
        <label v-else-if="step.kind === 'wait'">
          等待时长（毫秒）
          <input
            type="number"
            min="0"
            max="3600000"
            required
            v-model.number="step.ms"
            :disabled="disabled"
          />
        </label>

        <!-- Leaf: command -->
        <label v-else-if="step.kind === 'command'">
          Shell 命令
          <textarea
            required
            spellcheck="false"
            v-model="step.script"
            placeholder='notify-send "命中 $WAYTOK_X, $WAYTOK_Y"'
            :disabled="disabled"
          ></textarea>
          <small>以当前用户身份执行，仅使用你信任的命令。</small>
        </label>
      </div>
    </TransitionGroup>

    <small v-if="!steps.length" class="step-empty">
      {{ depth === 0 ? '还没有执行步骤，点击下方按钮添加触发块或动作。' : '当前分支暂无步骤。' }}
    </small>

    <div class="add-step-bar">
      <button
        type="button"
        :class="depth === 0 ? 'tonal full' : 'outline sm full'"
        :disabled="disabled"
        @click="menu = !menu"
      >
        <Plus />{{ depth === 0 ? '添加步骤' : '添加子步骤' }}
      </button>

      <Transition name="pop">
        <div v-if="menu" class="add-step-menu">
          <div v-if="depth < 5">
            <div class="add-step-group-label">触发与流程块</div>
            <div class="choices">
              <button
                v-for="kind in BLOCK_KINDS"
                :key="kind"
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
