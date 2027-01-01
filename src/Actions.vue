<script setup>
import { ref } from 'vue'
import { ArrowUp, ArrowDown, X, Plus, MousePointer2, Keyboard, Type, Timer, Terminal } from 'lucide-vue-next'
import { actions, action } from './tasks'
const steps = defineModel({ required: true })
const icons = { mouse: MousePointer2, key: Keyboard, text: Type, wait: Timer, command: Terminal }
const menu = ref(false)
const ids = new WeakMap()
function id(step) {
  if (!ids.has(step)) ids.set(step, crypto.randomUUID())
  return ids.get(step)
}
function move(i, change) {
  steps.value.splice(i + change, 0, steps.value.splice(i, 1)[0])
}
</script>

<template>
  <section>
    <h2><span>2</span>执行动作 <small>按顺序执行</small></h2>
    <article v-for="(a,i) in steps" :key="id(a)">
      <div class="line">
        <component :is="icons[a.kind]" />
        <b>{{ i+1 }}. {{ actions[a.kind] }}</b>
        <div class="spacer"></div>
        <button type="button" class="icon" title="上移" :disabled="!i" @click="move(i,-1)"><ArrowUp/></button>
        <button type="button" class="icon" title="下移" :disabled="i===steps.length-1" @click="move(i,1)"><ArrowDown/></button>
        <button type="button" class="icon" title="移除" @click="steps.splice(i,1)"><X/></button>
      </div>
      <template v-if="a.kind==='mouse'">
        <select v-model="a.button" aria-label="鼠标操作">
          <option value="left">左键单击</option><option value="double">左键双击</option>
          <option value="right">右键单击</option><option value="middle">中键单击</option><option value="move">仅移动</option>
        </select>
        <details @vue:mounted="({ el }) => { el.open = !!(a.dx || a.dy) }">
          <summary>相对命中点偏移</summary>
          <div class="row">
            <label>向右 px<input type="number" required v-model="a.dx"></label>
            <label>向下 px<input type="number" required v-model="a.dy"></label>
          </div>
        </details>
      </template>
      <label v-if="a.kind==='key'">键名或组合键<input required v-model="a.chord" placeholder="ctrl+shift+s"></label>
      <label v-if="a.kind==='text'">文本<textarea required v-model="a.text"></textarea></label>
      <label v-if="a.kind==='wait'">等待时长（毫秒）<input type="number" min="0" max="3600000" required v-model="a.ms"></label>
      <label v-if="a.kind==='command'">Shell 命令<textarea required spellcheck="false" v-model="a.script" placeholder='notify-send "命中 $WAYTOK_X, $WAYTOK_Y"'></textarea>
        <small>以当前用户身份执行，仅使用你信任的命令。</small>
      </label>
    </article>
    <button type="button" class="tonal full" @click="menu=!menu"><Plus/>添加动作</button>
    <div v-if="menu" class="choices">
      <button type="button" v-for="(label,kind) in actions" :key="kind" @click="steps.push(action(kind));menu=false">
        <component :is="icons[kind]"/>{{ label }}
      </button>
    </div>
  </section>
</template>
