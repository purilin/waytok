<script setup>
import { computed, nextTick, onMounted, onUnmounted, ref, watch } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { getCurrentWindow } from '@tauri-apps/api/window'
import {
  Plus,
  Monitor,
  RefreshCw,
  Copy,
  Trash2,
  Play,
  Square,
  Check,
  Activity,
  X,
  Layers,
  Clock3,
  Save,
  Palette,
  Sun,
  Moon,
  Laptop,
  ListTree,
  Eye,
  Columns2,
  ArrowRightLeft,
} from 'lucide-vue-next'
import {
  newTask,
  normalizeTask,
  migrateTopTriggerToBlock,
  hasStepKind,
  collectTriggers,
  summarizeTaskTrigger,
} from './tasks'
import {
  PRESET_SEEDS,
  loadThemeState,
  saveThemeState,
  applyTheme,
  extractSeedFromPalette,
  extractSeedFromImageElement,
} from './theme'
import TriggerFields from './TriggerFields.vue'
import StepList from './StepList.vue'
import PreviewView from './PreviewView.vue'

const list = ref([])
const screens = ref([])
const task = ref(newTask(''))
const state = ref({ logs: [] })

const ready = ref(false)
const pending = ref(false)
const refreshing = ref(false)
const inspecting = ref(false)
const notice = ref('')

const editor = ref(null)
const confirmBox = ref(null)
const question = ref('')
const logs = ref(null)
const previewRef = ref(null)

const view = ref('editor')
const selectedTriggerId = ref('')
const previewMode = ref('detect')
const previewFrame = ref(null)
const pendingPreviewAction = ref(null)

const theme = ref(loadThemeState())
const themeOpen = ref(false)
const themeAnchor = ref(null)

const selected = computed(() => screens.value.find((s) => s.name === task.value.display))
const saved = computed(() => list.value.find((t) => t.id === task.value.id))
const baseline = ref('')
const dirty = computed(() => JSON.stringify(task.value) !== baseline.value)
const locked = computed(() => !ready.value || pending.value || inspecting.value)
const started = ref(null)
const editingRun = computed(() => state.value.running && started.value?.id === task.value.id)
// If the webview was reloaded mid-run, the status name alone cannot identify a task.
const cannotDelete = computed(
  () => !saved.value || editingRun.value || (state.value.running && !started.value),
)

const unavailable = computed(() => {
  const d = selected.value
  if (!d?.online) return '会话不可用，请刷新或选择其他会话'
  if (!d.mouse && hasStepKind(task.value.actions, 'mouse')) return '会话未公布虚拟鼠标协议'
  if (!d.keyboard && hasStepKind(task.value.actions, ['key', 'text'])) return '会话未公布虚拟键盘协议'
  return ''
})

const activeTriggerObj = computed(() => {
  const entries = collectTriggers(task.value)
  if (!entries.length) return null
  return (entries.find((e) => e.id === selectedTriggerId.value) || entries[0]).trigger
})

watch(
  theme,
  (val) => {
    saveThemeState(val)
    applyTheme(val)
  },
  { deep: true },
)

watch(previewRef, (inst) => {
  if (inst && pendingPreviewAction.value) {
    const req = pendingPreviewAction.value
    pendingPreviewAction.value = null
    inst.captureForMode(req.mode)
  }
})

watch(
  () => task.value.display,
  (next, prev) => {
    if (prev && next !== prev) {
      previewFrame.value = null
    }
  },
)

let timer
let notification
let unlistenClose

function tell(msg) {
  notice.value = String(msg)
  clearTimeout(notification)
  notification = setTimeout(() => {
    notice.value = ''
  }, 5500)
}

function ask(msg) {
  question.value = msg
  confirmBox.value.returnValue = ''
  confirmBox.value.showModal()
  return new Promise((resolve) => {
    confirmBox.value.onclose = () => resolve(confirmBox.value.returnValue === 'yes')
  })
}

async function refresh() {
  refreshing.value = true
  try {
    screens.value = await invoke('sessions')
    if (!task.value.display) task.value.display = screens.value[0]?.name || ''
  } catch (err) {
    tell(err)
  } finally {
    refreshing.value = false
  }
}

function load(item) {
  task.value = item ? normalizeTask(item) : newTask(screens.value[0]?.name || '')
  baseline.value = JSON.stringify(task.value)
  selectedTriggerId.value = ''
}

async function select(item) {
  if (!dirty.value || (await ask('放弃尚未保存的修改？'))) load(item)
}

function duplicate() {
  task.value.id = crypto.randomUUID()
  task.value.name += ' 副本'
  tell('已复制为草稿')
}

async function remove() {
  if (cannotDelete.value) return
  if (!(await ask('删除「' + saved.value.name + '」和未保存的修改？'))) return
  await guard(async () => {
    const items = list.value.filter((t) => t.id !== task.value.id)
    await invoke('save', { items, expected: list.value })
    list.value = items
    load(items[0])
  })
}

async function guard(fn) {
  if (locked.value) return
  pending.value = true
  try {
    await fn()
  } catch (err) {
    tell(err)
  } finally {
    pending.value = false
  }
}

async function commit(run) {
  if (run && state.value.running) return
  if (editor.value && !editor.value.reportValidity()) return
  if (!task.value.name.trim() || !task.value.actions.length) {
    return tell('需要任务名称和至少一个步骤')
  }
  if (run && unavailable.value) {
    return tell(unavailable.value + '，请更换会话或移除对应动作')
  }
  if (
    run &&
    hasStepKind(task.value.actions, 'command') &&
    !(await ask('将以当前用户执行任务中的 Shell 命令，确认已检查内容？'))
  ) {
    return
  }
  await guard(async () => {
    const snapshot = JSON.parse(JSON.stringify(task.value))
    const items = saved.value
      ? list.value.map((t) => (t.id === snapshot.id ? snapshot : t))
      : [snapshot, ...list.value]
    await invoke('save', { items, expected: list.value })
    list.value = items
    baseline.value = JSON.stringify(snapshot)
    if (run) {
      await invoke('start', { task: snapshot })
      started.value = { id: snapshot.id, display: snapshot.display }
      state.value = {
        running: true,
        name: snapshot.name,
        phase: '准备中',
        cycles: 0,
        fired: 0,
        logs: [],
      }
      await update()
    } else {
      tell(editingRun.value ? '已保存，下次运行时生效' : '任务已保存')
    }
  })
}

function migrateLegacyTrigger() {
  migrateTopTriggerToBlock(task.value)
  selectedTriggerId.value = ''
  tell('已将前置触发条件转入步骤流')
}

function openPreviewForTrigger({ trigger: trigObj, mode = 'detect' }) {
  const entries = collectTriggers(task.value)
  const match = entries.find((entry) => entry.trigger === trigObj) || entries[0]
  if (match) selectedTriggerId.value = match.id
  previewMode.value = mode

  if (view.value === 'editor') {
    pendingPreviewAction.value = { mode }
    view.value = 'preview'
  } else if (previewRef.value) {
    nextTick(() => {
      previewRef.value?.captureForMode(mode)
    })
  } else {
    pendingPreviewAction.value = { mode }
  }
}

function handlePaletteExtracted({ palette, imageEl }) {
  let seed = null
  if (Array.isArray(palette) && palette.length) {
    seed = palette.length === 1 ? palette[0] : extractSeedFromPalette(palette)
  } else if (imageEl) {
    seed = extractSeedFromImageElement(imageEl)
  }
  if (seed) {
    theme.value.seed = seed
    tell(`已应用动态主题色 ${seed}`)
  }
}

let poll = 0
async function update() {
  const request = ++poll
  const status = await invoke('status')
  if (request === poll) state.value = status
}

async function stop() {
  try {
    await invoke('stop')
    await update()
  } catch (err) {
    tell(err)
  }
}

function onKeydown(e) {
  if (e.key === 'Escape') {
    if (themeOpen.value) {
      themeOpen.value = false
      return
    }
    if (state.value.running && !document.querySelector('dialog[open]')) {
      stop()
    }
  }
}

function onDocumentClick(e) {
  if (themeOpen.value && themeAnchor.value && !themeAnchor.value.contains(e.target)) {
    themeOpen.value = false
  }
}

async function closeWindow(event) {
  if (pending.value || confirmBox.value?.open) {
    event.preventDefault()
    return
  }
  if (ready.value && dirty.value) {
    const message = state.value.running
      ? '停止任务并放弃尚未保存的修改？'
      : '放弃尚未保存的修改并退出？'
    if (!(await ask(message))) event.preventDefault()
  }
}

onMounted(async () => {
  applyTheme(theme.value)
  window.addEventListener('keydown', onKeydown)
  window.addEventListener('pointerdown', onDocumentClick)
  try {
    unlistenClose = await getCurrentWindow().onCloseRequested(closeWindow)
    await refresh()
    list.value = await invoke('tasks')
    load(list.value[0])
    await update()
    ready.value = true
    timer = setInterval(() => update().catch(tell), 400)
  } catch (err) {
    notice.value = String(err)
  }
})

onUnmounted(() => {
  unlistenClose?.()
  clearInterval(timer)
  clearTimeout(notification)
  window.removeEventListener('keydown', onKeydown)
  window.removeEventListener('pointerdown', onDocumentClick)
})
</script>

<template>
  <aside>
    <div class="brand">
      <img width="36" height="36" alt="" src="../src-tauri/icons/icon.png" />
      <span>Waytok</span>
      <span class="brand-badge">M3</span>
    </div>

    <button class="new" :disabled="locked" @click="select()">
      <Plus />新建任务
    </button>

    <div class="caption">
      任务库 <span>{{ list.length }}</span>
    </div>

    <nav>
      <button
        v-for="item in list"
        :key="item.id"
        :class="{ active: item.id === task.id }"
        :disabled="locked"
        @click="select(item)"
      >
        <template v-if="state.running && started?.id === item.id">
          <span class="live-dot" aria-hidden="true"></span>
          <Activity class="running-icon" aria-label="运行中" />
        </template>
        <Layers v-else />
        <div>
          <b>{{ item.name }}</b>
          <small>{{ summarizeTaskTrigger(item) }} · {{ item.display }}</small>
        </div>
      </button>
      <small v-if="!list.length" class="empty">保存后，任务会出现在这里。</small>
    </nav>

    <div class="spacer"></div>

    <div class="aside-footer">
      <div ref="themeAnchor" class="theme-anchor">
        <button
          type="button"
          class="theme-trigger full"
          :aria-expanded="themeOpen"
          @click="themeOpen = !themeOpen"
        >
          <span class="seed-dot" :style="{ backgroundColor: theme.seed }"></span>
          <Palette />
          <span>动态配色</span>
          <div class="spacer"></div>
          <small class="mono">{{ theme.seed }}</small>
        </button>

        <Transition name="pop">
          <div v-if="themeOpen" class="theme-popover open-up" role="dialog" aria-label="动态配色工作室">
            <div class="theme-popover-title">
              <span>Material 3 动态配色</span>
              <button type="button" class="icon" title="关闭" @click="themeOpen = false">
                <X />
              </button>
            </div>

            <div class="mode-segment" role="group" aria-label="外观模式">
              <button
                type="button"
                :class="{ active: theme.mode === 'light' }"
                @click="theme.mode = 'light'"
              >
                <Sun />浅色
              </button>
              <button
                type="button"
                :class="{ active: theme.mode === 'system' }"
                @click="theme.mode = 'system'"
              >
                <Laptop />跟随
              </button>
              <button
                type="button"
                :class="{ active: theme.mode === 'dark' }"
                @click="theme.mode = 'dark'"
              >
                <Moon />深色
              </button>
            </div>

            <div class="swatch-grid">
              <button
                v-for="preset in PRESET_SEEDS"
                :key="preset.id"
                type="button"
                class="swatch"
                :class="{ active: theme.seed.toLowerCase() === preset.hex.toLowerCase() }"
                @click="theme.seed = preset.hex"
              >
                <span class="swatch-chip" :style="{ backgroundColor: preset.hex }">
                  <Check v-if="theme.seed.toLowerCase() === preset.hex.toLowerCase()" />
                </span>
                <span>{{ preset.name }}</span>
              </button>
            </div>

            <div class="theme-custom-row">
              <span style="font-size: 12.5px;">自定义种子色</span>
              <div class="line">
                <span class="mono" style="font-size: 12px;">{{ theme.seed }}</span>
                <input type="color" v-model="theme.seed" aria-label="自定义主题色" />
              </div>
            </div>

            <label class="theme-switch">
              <span>从预览画面自动取色</span>
              <input type="checkbox" v-model="theme.dynamicFromPreview" />
            </label>
          </div>
        </Transition>
      </div>

      <button class="log" @click="logs.showModal()">
        <Activity />运行记录
      </button>
      <small class="hint">窗口内按 Esc 停止</small>
    </div>
  </aside>

  <main :class="{ 'mode-preview': view === 'preview' }">
    <header class="line">
      <div class="spacer">
        <small>
          {{ editingRun ? '编辑下次运行的设置' : saved ? '编辑任务' : '新任务' }}
          {{ dirty ? ' · 未保存' : '' }}
        </small>
        <input
          class="title"
          form="editor"
          aria-label="任务名称"
          required
          maxlength="60"
          v-model="task.name"
          :disabled="locked"
        />
      </div>

      <div class="view-tabs" role="tablist" aria-label="工作区视图">
        <button
          type="button"
          role="tab"
          :aria-selected="view === 'editor'"
          :class="{ active: view === 'editor' }"
          @click="view = 'editor'"
        >
          <ListTree />编辑流程
        </button>
        <button
          type="button"
          role="tab"
          :aria-selected="view === 'preview'"
          :class="{ active: view === 'preview' }"
          @click="view = 'preview'"
        >
          <Eye />预览检测
        </button>
        <button
          type="button"
          role="tab"
          :aria-selected="view === 'split'"
          :class="{ active: view === 'split' }"
          @click="view = 'split'"
        >
          <Columns2 />分屏视图
        </button>
      </div>

      <button class="icon" title="复制任务" :disabled="locked" @click="duplicate">
        <Copy />
      </button>
      <button class="icon" title="删除任务" :disabled="locked || cannotDelete" @click="remove">
        <Trash2 />
      </button>
      <button class="outline" :disabled="locked" @click="commit(false)">
        <Save />保存
      </button>
      <button
        v-if="state.running"
        class="danger"
        :title="'停止「' + state.name + '」'"
        @click="stop"
      >
        <Square />停止
      </button>
      <button
        v-else
        class="primary"
        :disabled="locked || !!unavailable"
        @click="commit(true)"
      >
        <Play />运行
      </button>
    </header>

    <button
      v-if="state.phase"
      class="status"
      :class="{ live: state.running }"
      @click="logs.showModal()"
    >
      <span v-if="state.running" class="live-dot" aria-hidden="true"></span>
      <Activity v-else />
      <div class="spacer">
        <small v-if="state.running">
          按启动时的设置运行{{ started ? ' · ' + started.display : '' }}
        </small>
        {{ state.name }} · {{ state.phase }}
      </div>
      <span>检查 {{ state.cycles }} · 执行 {{ state.fired }}</span>
    </button>

    <div class="session line wrap" style="margin-bottom: 14px;">
      <Monitor /><b>目标会话</b>
      <select required aria-label="目标会话" v-model="task.display" :disabled="locked">
        <option v-if="!selected" :value="task.display">
          {{ task.display || '选择会话' }} · 未连接
        </option>
        <option v-for="s in screens" :key="s.name" :value="s.name">
          {{ s.name }}{{ s.current ? ' · 当前' : '' }}{{ s.online ? '' : ' · 离线' }}
        </option>
      </select>
      <button
        type="button"
        class="icon"
        title="刷新会话"
        :disabled="refreshing || locked"
        @click="refresh"
      >
        <RefreshCw />
      </button>
      <span class="spacer"></span>
      <small v-if="unavailable" class="warning">{{ unavailable }}</small>
      <small v-else-if="!selected?.capture" class="warning">未发现截图协议，请先试检测</small>
      <small v-else class="line"><Check />已连接</small>
    </div>

    <Transition name="view-slide" mode="out-in">
      <!-- Editor Only View -->
      <form
        v-if="view === 'editor'"
        id="editor"
        key="view-editor"
        ref="editor"
        @submit.prevent
        @invalid.capture="$event.target.closest('details')?.setAttribute('open', '')"
      >
        <fieldset :disabled="locked">
          <div class="editor-layout">
            <div class="column">
              <!-- Legacy Root Trigger Migration Card -->
              <section v-if="task.trigger && task.trigger.kind !== 'always'">
                <div class="line wrap">
                  <h2><span>!</span>全局前置触发条件</h2>
                  <div class="spacer"></div>
                  <button
                    type="button"
                    class="tonal sm"
                    :disabled="locked"
                    @click="migrateLegacyTrigger"
                  >
                    <ArrowRightLeft />转入步骤块
                  </button>
                </div>
                <small>
                  该任务使用旧版顶层触发条件，仍完全兼容；你也可以一键转入步骤流以支持嵌套和分支。
                </small>
                <TriggerFields
                  v-model="task.trigger"
                  :display="task.display"
                  :disabled="locked"
                  @error="tell"
                  @open-preview="
                    openPreviewForTrigger({ trigger: task.trigger, mode: $event.mode })
                  "
                />
              </section>

              <!-- Unified Step-Driven Workflow -->
              <section>
                <h2>
                  <span>1</span>执行步骤流
                  <small>条件检测、等待、循环与动作按顺序编排</small>
                </h2>
                <StepList
                  :key="task.id"
                  v-model="task.actions"
                  :display="task.display"
                  :disabled="locked"
                  :active-trigger-obj="activeTriggerObj"
                  @error="tell"
                  @preview-trigger="openPreviewForTrigger"
                />
              </section>
            </div>

            <div class="column">
              <section>
                <h2><Clock3 />运行节奏</h2>
                <div class="row">
                  <label>
                    启动等待 (ms)
                    <input
                      type="number"
                      required
                      min="0"
                      max="3600000"
                      v-model.number="task.delay"
                    />
                  </label>
                  <label>
                    检查间隔 (ms)
                    <input
                      type="number"
                      required
                      min="100"
                      max="3600000"
                      v-model.number="task.interval"
                    />
                  </label>
                </div>
                <div class="choices">
                  <button
                    v-for="ms in [250, 1000, 5000]"
                    :key="ms"
                    type="button"
                    :class="{ chosen: task.interval === ms }"
                    @click="task.interval = ms"
                  >
                    每 {{ ms / 1000 }} 秒
                  </button>
                </div>
                <div class="row align">
                  <label>
                    执行次数
                    <input
                      type="number"
                      required
                      min="0"
                      max="4294967295"
                      v-model.number="task.count"
                    />
                  </label>
                  <button
                    type="button"
                    class="outline"
                    :class="{ chosen: !task.count }"
                    @click="task.count = task.count ? 0 : 1"
                  >
                    {{ task.count ? '设为持续运行' : '持续运行 ✓' }}
                  </button>
                </div>
                <label
                  v-if="task.trigger.kind !== 'always' && task.trigger.kind !== 'point'"
                  class="line"
                >
                  <input type="checkbox" v-model="task.edge" />
                  目标消失后再次出现才触发
                </label>
              </section>
            </div>
          </div>
        </fieldset>
      </form>

      <!-- Dedicated Full Preview View -->
      <div v-else-if="view === 'preview'" key="view-preview" class="workspace-preview">
        <PreviewView
          ref="previewRef"
          v-model:frame="previewFrame"
          :task="task"
          :display="task.display"
          v-model:selected-trigger-id="selectedTriggerId"
          :initial-mode="previewMode"
          :busy="inspecting"
          :dynamic-from-preview="theme.dynamicFromPreview"
          :running="Boolean(state.running)"
          :running-name="state.name || ''"
          @busy="inspecting = $event"
          @error="tell"
          @notice="tell"
          @palette-extracted="handlePaletteExtracted"
          @stop="stop"
        />
      </div>

      <!-- Split View: Editor + Preview Side-by-Side -->
      <div v-else key="view-split" class="workspace-split">
        <form
          id="editor"
          ref="editor"
          @submit.prevent
          @invalid.capture="$event.target.closest('details')?.setAttribute('open', '')"
        >
          <fieldset :disabled="locked">
            <section v-if="task.trigger && task.trigger.kind !== 'always'">
              <div class="line wrap">
                <h2><span>!</span>全局前置触发条件</h2>
                <div class="spacer"></div>
                <button
                  type="button"
                  class="tonal sm"
                  :disabled="locked"
                  @click="migrateLegacyTrigger"
                >
                  <ArrowRightLeft />转入步骤块
                </button>
              </div>
              <TriggerFields
                v-model="task.trigger"
                :display="task.display"
                :disabled="locked"
                compact
                @error="tell"
                @open-preview="
                  openPreviewForTrigger({ trigger: task.trigger, mode: $event.mode })
                "
              />
            </section>

            <section>
              <h2>
                <span>1</span>执行步骤流
                <small>联动右侧画布</small>
              </h2>
              <StepList
                :key="task.id"
                v-model="task.actions"
                :display="task.display"
                :disabled="locked"
                :active-trigger-obj="activeTriggerObj"
                @error="tell"
                @preview-trigger="openPreviewForTrigger"
              />
            </section>

            <section>
              <h2><Clock3 />运行节奏</h2>
              <div class="row">
                <label>
                  启动等待 (ms)
                  <input
                    type="number"
                    required
                    min="0"
                    max="3600000"
                    v-model.number="task.delay"
                  />
                </label>
                <label>
                  检查间隔 (ms)
                  <input
                    type="number"
                    required
                    min="100"
                    max="3600000"
                    v-model.number="task.interval"
                  />
                </label>
              </div>
              <div class="choices">
                <button
                  v-for="ms in [250, 1000, 5000]"
                  :key="ms"
                  type="button"
                  :class="{ chosen: task.interval === ms }"
                  @click="task.interval = ms"
                >
                  每 {{ ms / 1000 }} 秒
                </button>
              </div>
              <div class="row align">
                <label>
                  执行次数
                  <input
                    type="number"
                    required
                    min="0"
                    max="4294967295"
                    v-model.number="task.count"
                  />
                </label>
                <button
                  type="button"
                  class="outline"
                  :class="{ chosen: !task.count }"
                  @click="task.count = task.count ? 0 : 1"
                >
                  {{ task.count ? '设为持续运行' : '持续运行 ✓' }}
                </button>
              </div>
              <label
                v-if="task.trigger.kind !== 'always' && task.trigger.kind !== 'point'"
                class="line"
              >
                <input type="checkbox" v-model="task.edge" />
                目标消失后再次出现才触发
              </label>
            </section>
          </fieldset>
        </form>

        <PreviewView
          ref="previewRef"
          v-model:frame="previewFrame"
          :task="task"
          :display="task.display"
          v-model:selected-trigger-id="selectedTriggerId"
          :initial-mode="previewMode"
          :busy="inspecting"
          :dynamic-from-preview="theme.dynamicFromPreview"
          :running="Boolean(state.running)"
          :running-name="state.name || ''"
          @busy="inspecting = $event"
          @error="tell"
          @notice="tell"
          @palette-extracted="handlePaletteExtracted"
          @stop="stop"
        />
      </div>
    </Transition>
  </main>

  <dialog ref="confirmBox" class="prompt">
    <h3>{{ question }}</h3>
    <form method="dialog" class="line">
      <div class="spacer"></div>
      <button>取消</button>
      <button value="yes" class="primary">确认</button>
    </form>
  </dialog>

  <dialog ref="logs" class="prompt">
    <div class="line">
      <h3>最近一次运行</h3>
      <div class="spacer"></div>
      <button class="icon" title="关闭" @click="logs.close()"><X /></button>
    </div>
    <p v-if="!state.logs.length">还没有运行记录</p>
    <p v-for="(log, i) in state.logs" :key="i">{{ log }}</p>
  </dialog>

  <button v-if="notice" role="status" class="notice" @click="notice = ''">
    {{ notice }}<X />
  </button>
</template>
