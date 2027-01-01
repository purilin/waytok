<script setup>
import { computed, nextTick, onMounted, onUnmounted, ref, watch } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { getCurrentWindow } from '@tauri-apps/api/window'
import { open as openDialog } from '@tauri-apps/plugin-dialog'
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
  ListTree,
  Eye,
  Columns2,
  ArrowRightLeft,
  Undo2,
  Redo2,
  LayoutTemplate,
  Sparkles,
  ChevronRight,
  Terminal,
  Eraser,
  MousePointerClick,
  Crosshair,
  Repeat,
  Image,
  Gamepad2,
} from 'lucide-vue-next'
import {
  TASK_PRESETS,
  newTask,
  createTaskFromPreset,
  normalizeTask,
  migrateTopTriggerToBlock,
  hasStepKind,
  collectTriggers,
  summarizeTaskTrigger,
} from './tasks'
import {
  loadThemeState,
  saveThemeState,
  applyTheme,
  extractSeedFromPalette,
  extractSeedFromImageElement,
} from './theme'
import { useSlidingIndicator } from './motion'
import TriggerFields from './TriggerFields.vue'
import StepList from './StepList.vue'
import ContextMenu from './ContextMenu.vue'
import SessionSelect from './SessionSelect.vue'
import FlowMiniMap from './FlowMiniMap.vue'
import PreviewView from './PreviewView.vue'
import ThemeStudio from './ThemeStudio.vue'

const DELAY_PRESETS = [
  { ms: 0, label: '0ms' },
  { ms: 1000, label: '1s' },
  { ms: 3000, label: '3s' },
  { ms: 5000, label: '5s' },
]

const INTERVAL_PRESETS = [
  { ms: 16, label: '16ms' },
  { ms: 33, label: '33ms' },
  { ms: 100, label: '100ms' },
  { ms: 250, label: '250ms' },
  { ms: 500, label: '500ms' },
]

const PRESET_ICONS = {
  'game-click': MousePointerClick,
  'detect-click': Image,
  'loop-click': Repeat,
  blank: Crosshair,
}

const ORDERED_PRESETS = [
  TASK_PRESETS.find((p) => p.id === 'game-click'),
  TASK_PRESETS.find((p) => p.id === 'detect-click'),
  TASK_PRESETS.find((p) => p.id === 'loop-click'),
  TASK_PRESETS.find((p) => p.id === 'blank'),
].filter(Boolean)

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
const logClearOffset = ref(0)

const view = ref('editor')
const VIEW_ORDER = { editor: 0, preview: 1, split: 2 }
const viewAxis = ref('md-axis-next')
const mainRef = ref(null)
const isScrolled = ref(false)
const navRef = ref(null)
const viewTabsRef = ref(null)
const selectedTriggerId = ref('')
const taskMenu = ref(null)
const renameId = ref('')
const renameText = ref('')
const stepListRef = ref(null)
const previewFrame = ref(null)

const {
  indicatorStyle: navIndicatorStyle,
  visible: navVisible,
  sync: syncNavIndicator,
} = useSlidingIndicator(navRef, 'button.active', 'y')

const {
  indicatorStyle: viewTabsStyle,
  sync: syncViewTabs,
} = useSlidingIndicator(viewTabsRef, 'button.active', 'x')

function onMainScroll(e) {
  isScrolled.value = (e.target?.scrollTop || 0) > 4
}

// Dynamic Theme & Wallpaper Studio state
const theme = ref(loadThemeState())
const themeOpen = ref(false)
const themeAnchor = ref(null)
const syncingWallpaper = ref(false)
const wallpaperThumbnail = ref('')
const wallpaperError = ref('')

// Template Popover state
const presetMenuOpen = ref(false)
const presetAnchor = ref(null)

// Undo / Redo History stack
const historyStack = ref([])
const historyIndex = ref(-1)
let historyDebounce = null
let restoringHistory = false

const selected = computed(() => screens.value.find((s) => s.name === task.value.display))
const isGamescopeSession = computed(() => {
  const s = selected.value
  if (!s) return false
  return (
    /^gamescope/i.test(s.name || '') ||
    s.compositor === 'gamescope' ||
    s.kind === 'gamescope'
  )
})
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

const canUndo = computed(() => historyIndex.value > 0 && !locked.value)
const canRedo = computed(
  () => historyIndex.value >= 0 && historyIndex.value < historyStack.value.length - 1 && !locked.value,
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

const visibleLogs = computed(() => {
  const all = state.value.logs || []
  const offset = Math.min(logClearOffset.value, all.length)
  return all.slice(offset)
})

const recentLogs = computed(() => visibleLogs.value.slice(-6))

const stepCountLabel = computed(() => {
  const n = task.value.actions?.length || 0
  return `${n} 步`
})

const cycleModeLabel = computed(() => {
  const c = Number(task.value.count || 0)
  return c === 0 ? '持续循环' : c === 1 ? '执行 1 次' : `重复 ${c} 次`
})

function formatMsShort(ms) {
  const n = Number(ms || 0)
  if (n === 0) return '0ms'
  if (n >= 1000 && n % 1000 === 0) return `${n / 1000}s`
  if (n >= 1000) return `${(n / 1000).toFixed(1)}s`
  return `${n}ms`
}

watch(
  theme,
  (val) => {
    saveThemeState(val)
    applyTheme(val)
  },
  { deep: true },
)

watch(
  () => (state.value.logs || []).length,
  (len) => {
    if (len < logClearOffset.value) {
      logClearOffset.value = 0
    }
  },
)

watch(
  task,
  () => {
    if (restoringHistory || !ready.value) return
    clearTimeout(historyDebounce)
    historyDebounce = setTimeout(() => {
      pushHistorySnapshot()
    }, 260)
  },
  { deep: true },
)

watch(
  () => task.value.display,
  (next, prev) => {
    if (prev && next !== prev) {
      previewFrame.value = null
    }
  },
)

watch(
  view,
  (next, prev) => {
    viewAxis.value = (VIEW_ORDER[next] ?? 0) >= (VIEW_ORDER[prev] ?? 0)
      ? 'md-axis-next'
      : 'md-axis-prev'
    if (next === 'preview') isScrolled.value = false
    nextTick(() => syncViewTabs())
  },
  { flush: 'pre' },
)

watch(
  [() => task.value.id, () => list.value.length],
  () => {
    nextTick(() => syncNavIndicator())
  },
  { flush: 'post' },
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

function resetHistory(snapshotStr) {
  clearTimeout(historyDebounce)
  historyStack.value = [snapshotStr]
  historyIndex.value = 0
}

function pushHistorySnapshot() {
  const snap = JSON.stringify(task.value)
  if (historyIndex.value >= 0 && historyStack.value[historyIndex.value] === snap) return
  const next = historyStack.value.slice(0, historyIndex.value + 1)
  next.push(snap)
  if (next.length > 40) next.shift()
  historyStack.value = next
  historyIndex.value = next.length - 1
}

function undo() {
  if (!canUndo.value) return
  clearTimeout(historyDebounce)
  restoringHistory = true
  historyIndex.value -= 1
  task.value = JSON.parse(historyStack.value[historyIndex.value])
  nextTick(() => {
    restoringHistory = false
  })
}

function redo() {
  if (!canRedo.value) return
  clearTimeout(historyDebounce)
  restoringHistory = true
  historyIndex.value += 1
  task.value = JSON.parse(historyStack.value[historyIndex.value])
  nextTick(() => {
    restoringHistory = false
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
  restoringHistory = true
  task.value = item ? normalizeTask(item) : newTask(screens.value[0]?.name || '')
  const snap = JSON.stringify(task.value)
  baseline.value = snap
  selectedTriggerId.value = ''
  resetHistory(snap)
  nextTick(() => {
    restoringHistory = false
  })
}

async function select(item) {
  if (item?.id === task.value.id) return true
  if (dirty.value && !(await ask(`「${task.value.name}」有未保存的修改，放弃修改并切换任务？`))) return false
  load(item)
  return true
}

async function saveList(items) {
  await invoke('save', { items, expected: list.value })
  list.value = items
}

function beginRename(item) {
  renameText.value = item.id === task.value.id ? task.value.name : item.name
  renameId.value = item.id
  nextTick(() => navRef.value?.querySelector('.rename-task')?.select())
}

function finishRename(item) {
  if (renameId.value !== item.id) return
  renameId.value = ''
  const name = renameText.value.trim()
  if (!name) return tell('任务名称不能为空')
  guard(async () => {
    await saveList(list.value.map(t => t.id === item.id ? { ...t, name } : t))
    if (task.value.id === item.id) {
      task.value.name = name
      baseline.value = JSON.stringify({ ...JSON.parse(baseline.value), name })
    }
  })
}

function moveTask(item, delta) {
  const items = [...list.value]
  const index = items.indexOf(item)
  items.splice(index, 1)
  items.splice(index + delta, 0, item)
  guard(() => saveList(items))
}

function taskContext(event, item, index) {
  if (locked.value) return
  const withTask = (fn) => async () => {
    if (await select(item)) {
      await nextTick()
      fn()
    }
  }
  taskMenu.value.open(event, [
    { label: '重命名', action: () => beginRename(item) },
    { label: '立即运行', disabled: state.value.running, action: withTask(() => commit(true)) },
    { label: '复制任务', action: withTask(duplicate) },
    { label: '上移', disabled: index === 0, action: () => moveTask(item, -1) },
    { label: '下移', disabled: index === list.value.length - 1, action: () => moveTask(item, 1) },
    { label: '删除任务', danger: true, disabled: state.value.running && (!started.value || started.value.id === item.id),
      action: () => remove(item) },
  ])
}

async function locateStep(path) {
  if (state.value.running && started.value && !editingRun.value) {
    const item = list.value.find(t => t.id === started.value.id)
    if (!item || !(await select(item))) return
  }
  if (view.value === 'preview') view.value = 'editor'
  await nextTick()
  stepListRef.value?.locate(path)
}

async function createFromPreset(presetId) {
  presetMenuOpen.value = false
  if (dirty.value && !(await ask('放弃尚未保存的修改并应用模板？'))) return
  restoringHistory = true
  task.value = createTaskFromPreset(presetId, task.value.display || screens.value[0]?.name || '')
  const snap = JSON.stringify(task.value)
  baseline.value = ''
  selectedTriggerId.value = ''
  resetHistory(snap)
  nextTick(() => {
    restoringHistory = false
  })
  const preset = TASK_PRESETS.find((p) => p.id === presetId)
  if (preset) tell(`已载入模板「${preset.name}」`)
}

function duplicate() {
  const copy = normalizeTask(task.value)
  copy.id = crypto.randomUUID()
  copy.name = copy.name.slice(0, 57) + ' 副本'
  load(copy)
  baseline.value = ''
  tell('已复制为草稿')
}

async function remove(item = saved.value) {
  if (!item || (state.value.running && (!started.value || started.value.id === item.id))) return
  if (!(await ask('删除「' + item.name + '」和未保存的修改？'))) return
  await guard(async () => {
    await saveList(list.value.filter(t => t.id !== item.id))
    if (item.id === task.value.id) load(list.value[0])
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
  const invalid = [...(editor.value?.elements || [])].find(el => el.willValidate && !el.validity.valid)
  if (invalid) {
    if (view.value === 'preview') view.value = 'editor'
    for (let el = invalid.parentElement; el; el = el.parentElement) {
      if (el.tagName === 'DETAILS') el.open = true
    }
    await nextTick()
    invalid.scrollIntoView({ block: 'center' })
    invalid.focus({ preventScroll: true })
    invalid.reportValidity()
    return
  }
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
    await saveList(items)
    baseline.value = JSON.stringify(snapshot)
    if (run) {
      await previewRef.value?.pauseLive()
      await invoke('start', { task: snapshot })
      started.value = snapshot
      logClearOffset.value = 0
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

function selectTriggerObj(trigObj) {
  if (!trigObj) return
  const entries = collectTriggers(task.value)
  const match = entries.find((entry) => entry.trigger === trigObj)
  if (match && selectedTriggerId.value !== match.id) {
    selectedTriggerId.value = match.id
  }
}

function openPreviewForTrigger({ trigger: trigObj, mode = 'detect' }) {
  const entries = collectTriggers(task.value)
  const match = entries.find((entry) => entry.trigger === trigObj) || entries[0]
  if (match) selectedTriggerId.value = match.id
  showPreview(mode)
}

function showPreview(mode, step) {
  if (view.value === 'editor') view.value = 'preview'
  nextTick(() => previewRef.value?.captureForMode(mode, step))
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

async function syncWallpaper({ path = null, silent = false } = {}) {
  if (syncingWallpaper.value) return
  syncingWallpaper.value = true
  if (!silent) wallpaperError.value = ''
  try {
    const res = await invoke('wallpaper_theme', { path })
    if (!res) return
    const changed =
      (res.path && res.path !== theme.value.wallpaperPath) ||
      (res.seed && res.seed.toLowerCase() !== theme.value.seed.toLowerCase())

    if (typeof res.path === 'string') theme.value.wallpaperPath = res.path
    if (typeof res.source === 'string') theme.value.wallpaperSource = res.source
    if (Array.isArray(res.palette)) theme.value.wallpaperPalette = res.palette
    if (typeof res.thumbnail === 'string') wallpaperThumbnail.value = res.thumbnail
    if (res.seed && (!silent || changed)) {
      theme.value.seed = res.seed
    }
    if (!silent) {
      tell(`已从 ${res.source || '桌面'} 壁纸提取配色`)
    }
  } catch (err) {
    if (!silent) {
      wallpaperError.value = String(err)
      tell(err)
    }
  } finally {
    syncingWallpaper.value = false
  }
}

async function pickWallpaper() {
  if (syncingWallpaper.value) return
  try {
    const file = await openDialog({
      filters: [{ name: '壁纸图片', extensions: ['png', 'jpg', 'jpeg', 'webp'] }],
    })
    if (!file) return
    const selectedPath = Array.isArray(file) ? file[0] : file
    if (selectedPath) {
      await syncWallpaper({ path: selectedPath, silent: false })
    }
  } catch (err) {
    wallpaperError.value = String(err)
    tell(err)
  }
}

async function copyLogs() {
  const text = visibleLogs.value.join('\n')
  if (!text) return
  try {
    await navigator.clipboard.writeText(text)
    tell('已复制运行日志')
  } catch {
    tell('无法访问剪贴板')
  }
}

function clearLogsView() {
  logClearOffset.value = (state.value.logs || []).length
}

let poll = 0
const detectionRate = ref(null)
let lastSample

async function update() {
  const request = ++poll
  const status = await invoke('status')
  if (request !== poll) return
  state.value = status
  if (!status.running) {
    lastSample = null
    detectionRate.value = null
    return
  }
  const now = performance.now()
  const n = status.detections || 0
  if (!lastSample || n < lastSample.n) {
    lastSample = { n, now }
  } else if (now - lastSample.now >= 1000) {
    detectionRate.value = ((n - lastSample.n) * 1000 / (now - lastSample.now)).toFixed(1)
    lastSample = { n, now }
  }
}

async function stop() {
  try {
    await invoke('stop')
    await update()
  } catch (err) {
    tell(err)
  }
}

function isTypingTarget(el) {
  if (!el) return false
  const tag = el.tagName
  if (tag === 'TEXTAREA' || el.isContentEditable) return true
  if (tag === 'INPUT') {
    const type = (el.type || 'text').toLowerCase()
    return !['checkbox', 'radio', 'button', 'submit', 'range', 'color'].includes(type)
  }
  return false
}

function onKeydown(e) {
  if (e.defaultPrevented || document.querySelector('dialog[open]')) return
  const mod = e.ctrlKey || e.metaKey
  if (mod && !e.altKey) {
    const key = e.key.toLowerCase()
    if (key === 's') {
      e.preventDefault()
      if (!locked.value) commit(false)
      return
    }
    if (key === 'enter') {
      e.preventDefault()
      if (state.value.running) stop()
      else if (!locked.value && !unavailable.value) commit(true)
      return
    }
    if (key === 'z' && !isTypingTarget(e.target)) {
      e.preventDefault()
      if (e.shiftKey) redo()
      else undo()
      return
    }
    if (key === 'y' && !isTypingTarget(e.target)) {
      e.preventDefault()
      redo()
      return
    }
  }

  if (e.key === 'Escape') {
    if (presetMenuOpen.value) {
      presetMenuOpen.value = false
      return
    }
    if (themeOpen.value) {
      themeOpen.value = false
      return
    }
    if (view.value !== 'editor' && previewRef.value?.escape()) return
    if (state.value.running) {
      stop()
    }
  }
}

function onDocumentClick(e) {
  if (themeOpen.value && themeAnchor.value && !themeAnchor.value.contains(e.target)) {
    themeOpen.value = false
  }
  if (presetMenuOpen.value && presetAnchor.value && !presetAnchor.value.contains(e.target)) {
    presetMenuOpen.value = false
  }
}

function onWindowFocus() {
  if (theme.value.dynamicFromWallpaper) {
    syncWallpaper({ path: null, silent: true })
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
  window.addEventListener('focus', onWindowFocus)
  if (theme.value.dynamicFromWallpaper) {
    syncWallpaper({ path: null, silent: true })
  }
  try {
    unlistenClose = await getCurrentWindow().onCloseRequested(closeWindow)
    await refresh()
    list.value = await invoke('tasks')
    load(list.value[0])
    await update()
    ready.value = true
    timer = setInterval(() => {
      if (state.value.running && !document.hidden) update().catch(tell)
    }, 100)
  } catch (err) {
    notice.value = String(err)
  }
})

onUnmounted(() => {
  unlistenClose?.()
  clearInterval(timer)
  clearTimeout(notification)
  clearTimeout(historyDebounce)
  window.removeEventListener('keydown', onKeydown)
  window.removeEventListener('pointerdown', onDocumentClick)
  window.removeEventListener('focus', onWindowFocus)
})
</script>

<template>
  <aside>
    <div class="brand">
      <img width="36" height="36" alt="" src="../src-tauri/icons/icon.png" />
      <div class="brand-copy">
        <span class="brand-name">Waytok</span>
        <small class="brand-sub">Wayland 自动化工作台</small>
      </div>
      <span
        class="brand-status-chip"
        :class="state.running ? 'is-live' : selected?.online ? 'is-ok' : 'is-off'"
        :title="state.running ? '任务运行中' : selected?.online ? '目标会话已连接' : '目标会话未连接'"
      >
        <span class="status-led" aria-hidden="true"></span>
        {{ state.running ? '运行中' : selected?.online ? '在线' : '离线' }}
      </span>
    </div>

    <div ref="presetAnchor" class="new-task-row">
      <button v-ripple class="new" :disabled="locked" @click="select()">
        <Plus />新建任务
      </button>
      <button
        v-ripple.center
        type="button"
        class="preset-trigger-btn"
        title="从预设模板新建"
        :aria-expanded="presetMenuOpen"
        :disabled="locked"
        @click="presetMenuOpen = !presetMenuOpen"
      >
        <LayoutTemplate />
      </button>

      <Transition name="pop">
        <div v-if="presetMenuOpen" class="preset-popover" role="menu" aria-label="快速模板">
          <div class="preset-popover-head">
            <Sparkles class="mini-icon" />
            <span>从预设模板开始</span>
          </div>
          <button
            v-for="preset in ORDERED_PRESETS"
            :key="preset.id"
            v-ripple
            type="button"
            class="preset-item"
            role="menuitem"
            @click="createFromPreset(preset.id)"
          >
            <span class="preset-item-icon" aria-hidden="true">
              <component :is="PRESET_ICONS[preset.id]" />
            </span>
            <span class="preset-item-copy">
              <b>{{ preset.name }}</b>
              <small>{{ preset.description }}</small>
            </span>
            <ChevronRight class="mini-icon preset-arrow" />
          </button>
        </div>
      </Transition>
    </div>

    <div class="caption">
      任务库 <span class="mono">{{ list.length }}</span>
    </div>

    <nav ref="navRef" class="has-indicator">
      <span
        v-show="navVisible"
        class="nav-active-pill"
        :style="navIndicatorStyle"
        aria-hidden="true"
      />
      <button
        v-for="(item, index) in list"
        :key="item.id"
        v-ripple
        :class="{ active: item.id === task.id }"
        :disabled="locked"
        @click="!renameId && select(item)"
        @dblclick="beginRename(item)"
        @contextmenu.prevent="taskContext($event, item, index)"
      >
        <span
          v-if="state.running && started?.id === item.id"
          class="md-waveform"
          aria-label="运行中"
        >
          <span></span><span></span><span></span>
        </span>
        <Layers v-else />
        <div>
          <input
            v-if="renameId === item.id"
            v-model="renameText" class="rename-task" aria-label="重命名任务" maxlength="60"
            @click.stop @dblclick.stop @keydown.enter.stop.prevent="finishRename(item)"
            @keydown.esc.stop.prevent="renameId = ''" @blur="finishRename(item)"
          />
          <b v-else>{{ item.id === task.id ? task.name : item.name }}</b>
          <small>{{ summarizeTaskTrigger(item) }} · {{ item.display }}</small>
        </div>
      </button>
      <small v-if="!list.length" class="empty">保存后，任务会出现在这里。</small>
    </nav>
    <ContextMenu ref="taskMenu" />

    <div class="spacer"></div>

    <div class="aside-footer">
      <div ref="themeAnchor" class="theme-anchor">
        <button
          v-ripple
          type="button"
          class="theme-trigger full"
          :aria-expanded="themeOpen"
          @click="themeOpen = !themeOpen"
        >
          <span class="trigger-triad" aria-hidden="true">
            <span class="triad-pip is-primary"></span>
            <span class="triad-pip is-secondary"></span>
            <span class="triad-pip is-tertiary"></span>
          </span>
          <Palette class="mini-icon" />
          <span class="theme-trigger-label">动态配色</span>
          <span v-if="theme.wallpaperSource" class="wallpaper-mini-badge">
            {{ theme.wallpaperSource }}
          </span>
          <div class="spacer"></div>
          <small class="mono">{{ theme.seed }}</small>
        </button>

        <ThemeStudio
          v-model="theme"
          v-model:open="themeOpen"
          :syncing-wallpaper="syncingWallpaper"
          :wallpaper-thumbnail="wallpaperThumbnail"
          :wallpaper-error="wallpaperError"
          @sync-wallpaper="syncWallpaper({ path: null })"
          @pick-wallpaper="pickWallpaper"
        />
      </div>

      <button v-ripple class="log" @click="logs.showModal()">
        <Activity />
        <span>运行记录</span>
        <span v-if="visibleLogs.length" class="log-count-pill mono">{{ visibleLogs.length }}</span>
      </button>
      <small class="hint" title="Ctrl+S 保存 · Ctrl+Enter 运行或停止 · Ctrl+Z / Y 撤销或重做 · Esc 退出选点或停止">Ctrl+S 保存 · Esc 停止</small>
    </div>
  </aside>

  <main
    ref="mainRef"
    :class="{ 'mode-preview': view === 'preview' }"
    @scroll.passive="onMainScroll"
  >
    <header class="command-deck line" :class="{ 'is-scrolled': isScrolled }">
      <div class="title-cluster spacer">
        <div class="draft-status-row">
          <span
            class="draft-pill"
            :class="dirty ? 'is-dirty' : editingRun ? 'is-live' : 'is-saved'"
          >
            <span class="draft-dot" aria-hidden="true"></span>
            {{
              dirty
                ? '未保存草稿'
                : editingRun
                  ? '编辑下次运行'
                  : saved
                    ? '已保存'
                    : '新建草稿'
            }}
          </span>
          <small v-if="saved && dirty" class="draft-sub-hint">改动尚未写入任务库</small>
        </div>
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

      <div class="history-cluster" role="group" aria-label="编辑历史">
        <button
          v-ripple.center
          type="button"
          class="icon"
          title="撤销 (Ctrl+Z)"
          :disabled="!canUndo"
          @click="undo"
        >
          <Undo2 />
        </button>
        <button
          v-ripple.center
          type="button"
          class="icon"
          title="重做 (Ctrl+Shift+Z)"
          :disabled="!canRedo"
          @click="redo"
        >
          <Redo2 />
        </button>
      </div>

      <div
        ref="viewTabsRef"
        class="view-tabs has-indicator"
        role="tablist"
        aria-label="工作区视图"
      >
        <span class="md-seg-indicator" :style="viewTabsStyle" aria-hidden="true" />
        <button
          v-ripple
          type="button"
          role="tab"
          :aria-selected="view === 'editor'"
          :class="{ active: view === 'editor' }"
          @click="view = 'editor'"
        >
          <ListTree />编辑流程
        </button>
        <button
          v-ripple
          type="button"
          role="tab"
          :aria-selected="view === 'preview'"
          :class="{ active: view === 'preview' }"
          @click="view = 'preview'"
        >
          <Eye />预览检测
        </button>
        <button
          v-ripple
          type="button"
          role="tab"
          :aria-selected="view === 'split'"
          :class="{ active: view === 'split' }"
          @click="view = 'split'"
        >
          <Columns2 />分屏视图
        </button>
      </div>

      <div class="deck-actions line">
        <button
          v-ripple.center
          class="icon"
          title="复制任务"
          :disabled="locked"
          @click="duplicate"
        >
          <Copy />
        </button>
        <button
          v-ripple.center
          class="icon"
          title="删除任务"
          :disabled="locked || cannotDelete"
          @click="remove()"
        >
          <Trash2 />
        </button>
        <button v-ripple class="outline" :disabled="locked" @click="commit(false)">
          <Save />保存
        </button>
        <button
          v-if="state.running"
          v-ripple
          class="danger"
          :title="'停止「' + state.name + '」'"
          @click="stop"
        >
          <Square />停止
        </button>
        <button
          v-else
          v-ripple
          class="primary"
          :disabled="locked || !!unavailable"
          @click="commit(true)"
        >
          <Play />运行
        </button>
      </div>
    </header>

    <Transition name="md-panel-fade">
      <button
        v-if="state.phase"
        v-ripple
        class="status"
        :class="{ live: state.running }"
        @click="logs.showModal()"
      >
        <span v-if="state.running" class="md-waveform" aria-hidden="true">
          <span></span><span></span><span></span>
        </span>
        <Activity v-else />
        <div class="spacer">
          <small v-if="state.running">
            按启动时的设置运行{{ started ? ' · ' + started.display : '' }}
          </small>
          {{ state.name }} · {{ state.phase }}
        </div>
        <span v-if="state.detections" class="mono" title="包括等待触发块的每次检测">
          检测 {{ state.detections }} 次{{ detectionRate ? ' · ' + detectionRate + ' Hz' : '' }}
        </span>
        <span class="mono">轮次 {{ state.cycles }} · 执行 {{ state.fired }}</span>
      </button>
    </Transition>

    <div class="session line wrap">
      <div class="session-select-group line">
        <b>目标会话</b>
        <SessionSelect v-model="task.display" :screens="screens" :disabled="locked"
          @refresh="refresh" @notice="tell" />
        <button
          v-ripple.center
          type="button"
          class="icon"
          title="刷新会话"
          :disabled="refreshing || locked"
          @click="refresh"
        >
          <RefreshCw :class="{ spin: refreshing }" />
        </button>
      </div>

      <span
        v-if="selected"
        class="protocol-chip"
        :class="isGamescopeSession ? 'is-gamescope' : 'is-wayland'"
      >
        <Gamepad2 v-if="isGamescopeSession" />
        <Monitor v-else />
        {{ isGamescopeSession ? 'Gamescope' : 'Wayland' }}
      </span>
      <span v-if="selected?.current" class="protocol-chip is-current">当前</span>

      <div class="cap-pills" aria-label="会话协议支持">
        <span class="cap-pill" :class="selected?.capture ? 'is-ok' : 'is-warn'">
          <span class="cap-dot" aria-hidden="true"></span>截图
        </span>
        <span class="cap-pill" :class="selected?.mouse ? 'is-ok' : 'is-warn'">
          <span class="cap-dot" aria-hidden="true"></span>鼠标
        </span>
        <span class="cap-pill" :class="selected?.keyboard ? 'is-ok' : 'is-warn'">
          <span class="cap-dot" aria-hidden="true"></span>键盘
        </span>
      </div>

      <span class="spacer"></span>
      <small v-if="unavailable" class="warning">{{ unavailable }}</small>
      <small v-else-if="!selected?.capture" class="warning">未发现截图协议，请先试检测</small>
      <small v-else class="session-ok-badge line"><Check class="mini-icon" />就绪</small>
    </div>

    <FlowMiniMap
      :steps="state.running && started ? started.actions : task.actions"
      :running="Boolean(state.running)"
      :active-step="state.active_step || []"
      :completed-steps="state.running ? state.completed_steps || [] : []"
      @locate="locateStep"
    />

    <!-- Starter Presets Strip for Brand-New Unsaved Drafts -->
    <Transition name="md-panel-fade">
      <div v-if="!saved && view !== 'preview'" class="starter-strip">
        <div class="starter-strip-label">
          <Sparkles class="mini-icon" />
          <span>快速开始模板</span>
        </div>
        <div class="starter-chips">
          <button
            v-for="preset in ORDERED_PRESETS"
            :key="preset.id"
            v-ripple
            type="button"
            class="starter-chip"
            :disabled="locked"
            :title="preset.description"
            @click="createFromPreset(preset.id)"
          >
            <component :is="PRESET_ICONS[preset.id]" class="mini-icon" />
            <span>{{ preset.name }}</span>
          </button>
        </div>
      </div>
    </Transition>

    <!-- Unified Workspace Grid: Single Form Across Editor & Split Views -->
    <div class="workspace-body" :class="`is-${view}`">
      <Transition :name="viewAxis">
        <form
          v-show="view !== 'preview'"
          id="editor"
          ref="editor"
          class="workspace-form"
          @submit.prevent
          @invalid.capture="$event.target.closest('details')?.setAttribute('open', '')"
        >
          <fieldset :disabled="locked">
            <div :class="view === 'editor' ? 'editor-layout' : 'split-editor-stack'">
              <div class="column">
                <!-- Legacy Root Trigger Migration Card -->
                <section v-if="task.trigger && task.trigger.kind !== 'always'" class="legacy-card">
                  <div class="line wrap">
                    <h2><span>!</span>全局前置触发条件</h2>
                    <div class="spacer"></div>
                    <button
                      v-ripple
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
                    :compact="view === 'split'"
                    @error="tell"
                    @open-preview="
                      openPreviewForTrigger({ trigger: task.trigger, mode: $event.mode })
                    "
                  />
                </section>

                <!-- Unified Step-Driven Workflow -->
                <section class="pipeline-section">
                  <h2>
                    <span>1</span>执行步骤流
                    <small>{{ view === 'split' ? '点击触发块联动右侧画布' : '按顺序添加动作、条件和循环' }}</small>
                  </h2>
                  <StepList
                    ref="stepListRef"
                    @pick-mouse="showPreview('mouse', $event)"
                    :key="task.id"
                    v-model="task.actions"
                    :display="task.display"
                    :disabled="locked"
                    :active-trigger-obj="activeTriggerObj"
                    :upstream-hit="Boolean(task.trigger && task.trigger.kind !== 'always')"
                    @error="tell"
                    @preview-trigger="openPreviewForTrigger"
                    @select-trigger="selectTriggerObj"
                  />
                </section>
              </div>

              <div class="column rhythm-telemetry-col">
                <!-- Execution Rhythm & Visual Timeline Card -->
                <section class="rhythm-card">
                  <h2><Clock3 />运行节奏</h2>

                  <div class="rhythm-timeline" aria-label="执行节奏示意">
                    <div class="rhythm-node">
                      <small>启动等待</small>
                      <b class="mono">{{ formatMsShort(task.delay) }}</b>
                    </div>
                    <ChevronRight class="rhythm-arrow mini-icon" />
                    <div class="rhythm-node is-accent">
                      <small>步骤执行</small>
                      <b class="mono">{{ stepCountLabel }}</b>
                    </div>
                    <ChevronRight class="rhythm-arrow mini-icon" />
                    <div class="rhythm-node">
                      <small>检查间隔</small>
                      <b class="mono">{{ formatMsShort(task.interval) }}</b>
                    </div>
                    <ChevronRight class="rhythm-arrow mini-icon" />
                    <div class="rhythm-node is-tertiary">
                      <small>循环模式</small>
                      <b>{{ cycleModeLabel }}</b>
                    </div>
                  </div>

                  <div class="preset-input-group">
                    <label>
                      启动等待 (ms)
                      <input
                        type="number"
                        required
                        min="0"
                        max="3600000"
                        class="mono"
                        v-model.number="task.delay"
                      />
                    </label>
                    <div class="quick-mini-chips" role="group" aria-label="启动等待预设">
                      <button
                        v-for="p in DELAY_PRESETS"
                        :key="p.ms"
                        v-ripple
                        type="button"
                        class="mini-chip mono"
                        :class="{ active: task.delay === p.ms }"
                        @click="task.delay = p.ms"
                      >
                        {{ p.label }}
                      </button>
                    </div>
                  </div>

                  <div class="preset-input-group">
                    <label>
                      检查间隔 (ms)
                      <input
                        type="number"
                        required
                        min="16"
                        max="3600000"
                        class="mono"
                        v-model.number="task.interval"
                      />
                    </label>
                    <div class="quick-mini-chips" role="group" aria-label="检查间隔预设">
                      <button
                        v-for="p in INTERVAL_PRESETS"
                        :key="p.ms"
                        v-ripple
                        type="button"
                        class="mini-chip mono"
                        :class="{ active: task.interval === p.ms }"
                        @click="task.interval = p.ms"
                      >
                        {{ p.label }}
                      </button>
                    </div>
                  </div>

                  <div class="row align">
                    <label>
                      执行次数
                      <input
                        type="number"
                        required
                        min="0"
                        max="4294967295"
                        class="mono"
                        v-model.number="task.count"
                      />
                    </label>
                    <button
                      v-ripple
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
                    <input type="checkbox" class="md-checkbox" v-model="task.edge" />
                    目标消失后再次出现才触发
                  </label>
                </section>

                <!-- Live Activity & Telemetry Card (editor view) -->
                <section v-if="view === 'editor'" class="telemetry-card">
                  <div class="line">
                    <h2><Terminal />实时遥测与日志</h2>
                    <div class="spacer"></div>
                    <button v-ripple type="button" class="outline sm" @click="logs.showModal()">
                      全部日志
                    </button>
                  </div>

                  <div class="telemetry-stats">
                    <div class="stat-tile">
                      <small>检查周期</small>
                      <b class="mono">{{ state.cycles ?? 0 }}</b>
                    </div>
                    <div class="stat-tile is-accent">
                      <small>触发执行</small>
                      <b class="mono">{{ state.fired ?? 0 }}</b>
                    </div>
                    <div class="stat-tile">
                      <small>状态</small>
                      <b>{{ state.running ? (state.phase || '运行中') : '待命' }}</b>
                    </div>
                  </div>

                  <div class="mini-log-console" aria-live="polite">
                    <div v-if="!recentLogs.length" class="mini-log-empty">
                      暂无运行日志，按 Ctrl+Enter 或点击右上角「运行」启动任务。
                    </div>
                    <div
                      v-for="(line, idx) in recentLogs"
                      :key="idx"
                      class="mini-log-line mono"
                    >
                      {{ line }}
                    </div>
                  </div>

                  <div class="shortcut-legend" aria-label="快捷键提示">
                    <span><kbd>Ctrl+S</kbd> 保存</span>
                    <span><kbd>Ctrl+↵</kbd> 运行/停止</span>
                    <span><kbd>Ctrl+Z</kbd> 撤销</span>
                    <span><kbd>Ctrl+Y</kbd> 重做</span>
                    <span><kbd>Esc</kbd> 退出选点或停止</span>
                  </div>
                </section>
              </div>
            </div>
          </fieldset>
        </form>
      </Transition>

      <!-- Live Preview Workspace (shared across preview & split without remounting) -->
      <Transition :name="viewAxis">
        <div
          v-show="view !== 'editor'"
          :class="view === 'preview' ? 'workspace-preview' : 'split-preview-pane'"
        >
          <PreviewView
            ref="previewRef"
            v-model:frame="previewFrame"
            :task="task"
            :display="task.display"
            v-model:selected-trigger-id="selectedTriggerId"
            :active="view !== 'editor'"
            :online="Boolean(selected?.online)"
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
    </div>
  </main>

  <dialog ref="confirmBox" class="prompt">
    <h3>{{ question }}</h3>
    <form method="dialog" class="line">
      <div class="spacer"></div>
      <button v-ripple>取消</button>
      <button v-ripple value="yes" class="primary">确认</button>
    </form>
  </dialog>

  <dialog ref="logs" class="prompt logs-dialog">
    <div class="line">
      <h3>最近一次运行</h3>
      <div class="spacer"></div>
      <button
        v-ripple
        type="button"
        class="outline sm"
        :disabled="!visibleLogs.length"
        @click="copyLogs"
      >
        <Copy class="mini-icon" />复制
      </button>
      <button
        v-ripple
        type="button"
        class="outline sm"
        :disabled="!visibleLogs.length"
        @click="clearLogsView"
      >
        <Eraser class="mini-icon" />清空
      </button>
      <button v-ripple.center class="icon" title="关闭" @click="logs.close()"><X /></button>
    </div>
    <p v-if="!visibleLogs.length">还没有运行记录</p>
    <p v-for="(log, i) in visibleLogs" :key="i" class="mono log-entry">{{ log }}</p>
  </dialog>

  <Transition name="md-snackbar">
    <button v-if="notice" v-ripple role="status" class="notice" @click="notice = ''">
      {{ notice }}<X />
    </button>
  </Transition>
</template>
