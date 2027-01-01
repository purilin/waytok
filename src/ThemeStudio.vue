<script setup>
import { computed, nextTick, ref, watch } from 'vue'
import { X, Sun, Laptop, Moon, Check, Image, RefreshCw, FolderOpen, Sparkles } from 'lucide-vue-next'
import { PRESET_SEEDS } from './theme'
import { useSlidingIndicator } from './motion'

const theme = defineModel({ required: true })
const open = defineModel('open', { type: Boolean, default: false })

const props = defineProps({
  syncingWallpaper: { type: Boolean, default: false },
  wallpaperThumbnail: { type: String, default: '' },
  wallpaperError: { type: String, default: '' },
})

const emit = defineEmits(['sync-wallpaper', 'pick-wallpaper'])

const modeSegRef = ref(null)
const {
  indicatorStyle: modeIndicatorStyle,
  sync: syncModeIndicator,
} = useSlidingIndicator(modeSegRef, 'button.active', 'x')

watch(
  [() => theme.value?.mode, open],
  () => {
    nextTick(() => syncModeIndicator())
  },
  { flush: 'post' },
)

const wallpaperFilename = computed(() => {
  const p = theme.value?.wallpaperPath
  if (!p) return '自动检测桌面壁纸'
  const parts = String(p).split(/[\\/]/)
  return parts[parts.length - 1] || p
})

const wallpaperSourceLabel = computed(() => theme.value?.wallpaperSource || '系统壁纸')

function isSeedActive(hex) {
  return (theme.value?.seed || '').toLowerCase() === (hex || '').toLowerCase()
}

function handleSyncWallpaper() {
  const path = theme.value?.wallpaperPath || undefined
  emit('sync-wallpaper', path ? { path } : {})
}
</script>

<template>
  <Transition name="pop">
    <div v-if="open" class="theme-popover open-up" role="dialog" aria-label="动态配色工作室">
      <div class="theme-popover-title">
        <span class="studio-heading">
          <Sparkles class="mini-icon studio-spark" />
          <span>动态配色工作室</span>
        </span>
        <div class="studio-title-right">
          <span class="triad-dots" aria-hidden="true" title="当前主题三原色">
            <span class="triad-dot is-primary"></span>
            <span class="triad-dot is-secondary"></span>
            <span class="triad-dot is-tertiary"></span>
          </span>
          <button
            v-ripple.center
            type="button"
            class="icon"
            title="关闭"
            @click="open = false"
          >
            <X />
          </button>
        </div>
      </div>

      <div ref="modeSegRef" class="mode-segment has-indicator" role="group" aria-label="外观模式">
        <span
          class="md-seg-indicator is-primary"
          :style="modeIndicatorStyle"
          aria-hidden="true"
        />
        <button
          v-ripple
          type="button"
          :class="{ active: theme.mode === 'light' }"
          @click="theme.mode = 'light'"
        >
          <Sun />浅色
        </button>
        <button
          v-ripple
          type="button"
          :class="{ active: theme.mode === 'system' }"
          @click="theme.mode = 'system'"
        >
          <Laptop />跟随
        </button>
        <button
          v-ripple
          type="button"
          :class="{ active: theme.mode === 'dark' }"
          @click="theme.mode = 'dark'"
        >
          <Moon />深色
        </button>
      </div>

      <!-- Matte MD3 Dynamic Wallpaper Studio Card -->
      <div class="wallpaper-card">
        <div class="wallpaper-hero" :class="{ 'has-thumb': Boolean(wallpaperThumbnail) }">
          <img
            v-if="wallpaperThumbnail"
            :src="wallpaperThumbnail"
            alt="当前壁纸预览"
            class="wallpaper-hero-img"
          />
          <div v-else class="wallpaper-hero-ambient" aria-hidden="true">
            <Image class="wallpaper-placeholder-icon" />
          </div>

          <div class="wallpaper-hero-overlay">
            <span class="wallpaper-source-pill">{{ wallpaperSourceLabel }}</span>
            <span class="wallpaper-file-label" :title="theme.wallpaperPath || wallpaperFilename">
              {{ wallpaperFilename }}
            </span>
          </div>
        </div>

        <div class="wallpaper-actions">
          <button
            v-ripple
            type="button"
            class="tonal sm"
            :disabled="syncingWallpaper"
            @click="handleSyncWallpaper"
          >
            <RefreshCw class="mini-icon" :class="{ spin: syncingWallpaper }" />
            {{ syncingWallpaper ? '同步中…' : '同步壁纸' }}
          </button>
          <button
            v-ripple
            type="button"
            class="outline sm"
            :disabled="syncingWallpaper"
            @click="$emit('pick-wallpaper')"
          >
            <FolderOpen class="mini-icon" />选图...
          </button>
        </div>

        <Transition name="md-panel-fade">
          <div
            v-if="theme.wallpaperPalette?.length"
            class="wallpaper-palette-block"
          >
            <span class="palette-caption">壁纸提取色板</span>
            <div class="wallpaper-palette" role="group" aria-label="壁纸提取色板">
              <button
                v-for="hex in theme.wallpaperPalette"
                :key="hex"
                v-ripple.center
                type="button"
                class="wallpaper-chip"
                :class="{ active: isSeedActive(hex) }"
                :style="{ backgroundColor: hex }"
                :title="`应用壁纸色 ${hex}`"
                :aria-label="`应用壁纸色 ${hex}`"
                @click="theme.seed = hex"
              >
                <Check v-if="isSeedActive(hex)" class="chip-check" />
              </button>
            </div>
          </div>
        </Transition>

        <Transition name="md-panel-fade">
          <small v-if="wallpaperError" class="wallpaper-error">
            {{ wallpaperError }}
          </small>
        </Transition>

        <label class="theme-switch">
          <span>启动时跟随桌面壁纸</span>
          <input
            type="checkbox"
            class="md-switch"
            v-model="theme.dynamicFromWallpaper"
          />
        </label>
      </div>

      <!-- Curated Expressive Preset Seeds -->
      <div class="swatch-grid">
        <button
          v-for="preset in PRESET_SEEDS"
          :key="preset.id"
          v-ripple
          type="button"
          class="swatch"
          :class="{ active: isSeedActive(preset.hex) }"
          @click="theme.seed = preset.hex"
        >
          <span class="swatch-chip" :style="{ backgroundColor: preset.hex }">
            <Check v-if="isSeedActive(preset.hex)" />
          </span>
          <span>{{ preset.name }}</span>
        </button>
      </div>

      <div class="theme-custom-row">
        <span class="custom-label">自定义种子色</span>
        <div class="line">
          <span class="mono custom-hex">{{ theme.seed }}</span>
          <input type="color" v-model="theme.seed" aria-label="自定义主题色" />
        </div>
      </div>

      <label class="theme-switch">
        <span>从预览画面自动取色</span>
        <input
          type="checkbox"
          class="md-switch"
          v-model="theme.dynamicFromPreview"
        />
      </label>
    </div>
  </Transition>
</template>

<style scoped>
.studio-heading {
  display: inline-flex;
  align-items: center;
  gap: 7px;
}

.studio-spark {
  color: var(--md-primary);
}

.studio-title-right {
  display: inline-flex;
  align-items: center;
  gap: 6px;
}

.triad-dots {
  display: inline-flex;
  align-items: center;
  padding: 4px 7px;
  border-radius: var(--md-shape-full);
  background: var(--md-surface-container);
}

.triad-dot {
  width: 10px;
  height: 10px;
  border-radius: 50%;
  border: 1.5px solid var(--md-surface-container);
  margin-left: -3px;
}

.triad-dot:first-child {
  margin-left: 0;
}

.triad-dot.is-primary {
  background: var(--md-primary);
}

.triad-dot.is-secondary {
  background: var(--md-secondary);
}

.triad-dot.is-tertiary {
  background: var(--md-tertiary);
}

.wallpaper-card {
  display: flex;
  flex-direction: column;
  gap: 10px;
  padding: 12px;
  border-radius: var(--md-shape-lg);
  background: var(--md-surface-container);
}

.wallpaper-hero {
  position: relative;
  height: 80px;
  border-radius: var(--md-shape-md);
  overflow: hidden;
  background: var(--md-surface-container-highest);
}

.wallpaper-hero-img {
  width: 100%;
  height: 100%;
  object-fit: cover;
  display: block;
}

.wallpaper-hero-ambient {
  position: relative;
  width: 100%;
  height: 100%;
  display: grid;
  place-items: center;
  background: var(--md-primary-container);
}

.wallpaper-placeholder-icon {
  width: 24px;
  height: 24px;
  color: var(--md-on-primary-container);
  opacity: 0.72;
}

.wallpaper-hero-overlay {
  position: absolute;
  inset: auto 0 0 0;
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 6px;
  padding: 6px 8px;
  background: linear-gradient(to top, rgba(12, 16, 15, 0.76), rgba(12, 16, 15, 0.14) 76%, transparent);
  color: #f4f7f6;
}

.wallpaper-source-pill {
  padding: 2px 8px;
  border-radius: var(--md-shape-full);
  background: rgba(18, 24, 22, 0.72);
  color: #ffffff;
  font: var(--md-type-label-sm);
  font-size: 10.5px;
  white-space: nowrap;
  flex-shrink: 0;
}

.wallpaper-file-label {
  font-size: 11px;
  opacity: 0.92;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  min-width: 0;
}

.wallpaper-actions {
  display: grid;
  grid-template-columns: 1fr auto;
  gap: 8px;
}

.wallpaper-palette-block {
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.palette-caption {
  font: var(--md-type-label-sm);
  color: var(--md-on-surface-variant);
}

.wallpaper-palette {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 7px;
}

.wallpaper-chip {
  width: 28px;
  height: 28px;
  min-height: 28px;
  padding: 0;
  border-radius: 50%;
  border: 2px solid color-mix(in srgb, var(--md-surface-container) 75%, transparent);
  box-shadow: var(--md-elev-1);
  color: #ffffff;
  transition:
    transform var(--md-dur-short4) var(--md-spring-expressive),
    border-radius var(--md-dur-medium1) var(--md-spring-spatial),
    box-shadow var(--md-dur-short3) var(--md-ease-standard);
}

.wallpaper-chip:enabled:hover {
  transform: scale(1.12);
}

.wallpaper-chip.active {
  border-radius: var(--md-shape-sm);
  border-color: var(--md-on-surface);
  transform: scale(1.06);
  box-shadow: 0 0 0 2px var(--md-surface-container), var(--md-elev-2);
}

.chip-check {
  width: 13px;
  height: 13px;
  filter: drop-shadow(0 1px 2px rgba(0, 0, 0, 0.45));
}

.wallpaper-error {
  padding: 6px 10px;
  border-radius: var(--md-shape-sm);
  background: var(--md-error-container);
  color: var(--md-on-error-container);
  font: var(--md-type-body-sm);
  line-height: 1.4;
}

.custom-label {
  font: var(--md-type-label-md);
  color: var(--md-on-surface);
}

.custom-hex {
  font-size: 12px;
  color: var(--md-on-surface-variant);
}
</style>
