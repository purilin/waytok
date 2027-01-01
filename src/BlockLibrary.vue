<script setup>
import { nextTick, ref } from 'vue'
import { actions, cloneStep, fitsStepDepth, loadBlocks, saveBlocks } from './tasks'

const props = defineProps({ depth: Number, disabled: Boolean, steps: Array })
const emit = defineEmits(['error', 'insert'])
const dialog = ref(null)
const input = ref(null)
const blocks = ref([])
const source = ref([])
const name = ref('')
const mode = ref('list')
const selected = ref(null)
const error = ref('')

function open(step) {
  try {
    blocks.value = loadBlocks()
  } catch (err) {
    emit('error', err)
    return
  }
  edit(step ? 'save' : 'list', step)
  dialog.value.showModal()
}

function reset() {
  blocks.value = []
  source.value = []
  selected.value = null
  mode.value = 'list'
}

function edit(next, item) {
  error.value = ''
  mode.value = next
  selected.value = item
  if (next === 'save') source.value = item ? [item] : props.steps
  name.value = item?.name || actions[item?.kind] || ''
  nextTick(() => input.value?.select())
}

function commit() {
  if (props.disabled) return
  const title = name.value.trim()
  if (mode.value !== 'delete' && (!title || blocks.value.some(b => b !== selected.value && b.name === title))) {
    error.value = title ? '此名称已使用，请换一个名称。' : '请输入名称。'
    return
  }
  const next = [...blocks.value]
  if (mode.value === 'save') next.push({ name: title, steps: cloneStep(source.value) })
  else if (mode.value === 'delete') next.splice(next.indexOf(selected.value), 1)
  else next[next.indexOf(selected.value)] = { ...selected.value, name: title }
  try {
    saveBlocks(next)
    blocks.value = next
    edit('list')
  } catch (err) {
    error.value = '无法保存预制块，' + err.message
  }
}

function insert(block) {
  if (props.disabled || !fitsStepDepth(block.steps, props.depth)) return
  emit('insert', cloneStep(block.steps))
  dialog.value.close()
}

defineExpose({ open })
</script>

<template>
  <Teleport to="body">
    <dialog ref="dialog" class="block-library" aria-label="预制块" @close="reset">
      <div class="line">
        <strong class="spacer">预制块</strong>
        <button type="button" class="sm" @click="dialog.close()">关闭</button>
      </div>
      <template v-if="mode === 'list'">
        <p>保存在本机。插入的副本可独立编辑。</p>
        <button type="button" class="tonal sm" :disabled="disabled || !steps.length" @click="edit('save')">
          {{ depth ? '保存本层步骤' : '保存整段流程' }} · {{ steps.length }} 步
        </button>
        <p v-if="!blocks.length">暂无预制块。也可以右键单个步骤保存。</p>
        <div v-for="block in blocks" :key="block.name" class="line wrap library-row">
          <div class="spacer">
            <strong>{{ block.name }}</strong>
            <small>{{ block.steps.length }} 步 · {{ block.steps.map(s => s.name || actions[s.kind]).join(' → ') }}</small>
          </div>
          <button type="button" class="sm" :disabled="disabled" @click="edit('rename', block)">改名</button>
          <button type="button" class="sm" :disabled="disabled" @click="edit('delete', block)">删除</button>
          <button type="button" class="tonal sm" :disabled="disabled || !fitsStepDepth(block.steps, depth)" @click="insert(block)">
            {{ fitsStepDepth(block.steps, depth) ? '插入' : '超过嵌套上限' }}
          </button>
        </div>
      </template>
      <form v-else @submit.prevent="commit">
        <p v-if="mode === 'delete'">删除「{{ selected.name }}」？已插入的步骤会保留。</p>
        <label v-else>
          {{ mode === 'save' ? '保存为预制块' : '修改预制块名称' }}
          <input ref="input" v-model="name" placeholder="预制块名称" maxlength="80" required />
        </label>
        <small v-if="error" role="alert">{{ error }}</small>
        <div class="line">
          <button type="button" @click="edit('list')">取消</button>
          <button type="submit" class="tonal" :disabled="disabled">{{ mode === 'delete' ? '确认删除' : '保存' }}</button>
        </div>
      </form>
    </dialog>
  </Teleport>
</template>

<style scoped>
.block-library { max-width: 520px; overflow-wrap: anywhere; }
.block-library form { display: grid; gap: 16px; margin-top: 16px; }
.library-row { padding: 12px 0; border-bottom: 1px solid var(--md-card-border); }
.library-row .spacer { min-width: 120px; }
.library-row small { display: block; max-height: 4em; overflow: auto; }
</style>
