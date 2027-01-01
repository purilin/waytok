<script setup>
import { computed } from 'vue'
import { X, Sun, Laptop, Moon, Check, Image, RefreshCw, FolderOpen, Sparkles } from 'lucide-vue-next'
import { PRESET_SEEDS } from './theme'

const theme = defineModel({ required: true })
const open = defineModel('open', { type: Boolean, default: false })

const props = defineProps({
  syncingWallpaper: { type: Boolean, default: false },
  wallpaperThumbnail: { type: String, default: '' },
  wallpaperError: { type: String, default: '' },
})

const emit = defineEmits(['sync-wallpaper', 'pick-wallpaper'])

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
          <button type="button" class="icon" title="关闭" @click="open = false">
            <X />
          </button>
        </div>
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

      <!-- Rich Dynamic Wallpaper Studio Card -->
      <div class="wallpaper-card">
        <div class="wallpaper-hero" :class="{ 'has-thumb': Boolean(wallpaperThumbnail) }">
          <img
            v-if="wallpaperThumbnail"
            :src="wallpaperThumbnail"
            alt="当前壁纸预览"
            class="wallpaper-hero-img"
          />
          <div v-else class="wallpaper-hero-ambient" aria-hidden="true">
            <span class="ambient-orb orb-1"></span>
            <span class="ambient-orb orb-2"></span>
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
            type="button"
            class="tonal sm"
            :disabled="syncingWallpaper"
            @click="handleSyncWallpaper"
          >
            <RefreshCw class="mini-icon" :class="{ spin: syncingWallpaper }" />
            {{ syncingWallpaper ? '同步中…' : '同步壁纸' }}
          </button>
          <button
            type="button"
            class="outline sm"
            :disabled="syncingWallpaper"
            @click="$emit('pick-wallpaper')"
          >
            <FolderOpen class="mini-icon" />选图...
          </button>
        </div>

        <div
          v-if="theme.wallpaperPalette?.length"
          class="wallpaper-palette-block"
        >
          <span class="palette-caption">壁纸提取色板</span>
          <div class="wallpaper-palette" role="group" aria-label="壁纸提取色板">
            <button
              v-for="hex in theme.wallpaperPalette"
              :key="hex"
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

        <small v-if="wallpaperError" class="wallpaper-error">
          {{ wallpaperError }}
        </small>

        <label class="theme-switch">
          <span>启动时跟随桌面壁纸</span>
          <input type="checkbox" v-model="theme.dynamicFromWallpaper" />
        </label>
      </div>

      <!-- Curated Expressive Preset Seeds -->
      <div class="swatch-grid">
        <button
          v-for="preset in PRESET_SEEDS"
          :key="preset.id"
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
        <input type="checkbox" v-model="theme.dynamicFromPreview" />
      </label>
    </div>
  </Transition>
</template>

<style scoped>
.studio-heading {
  display: inline-flex;
  align-items: center;
  gap: 6px;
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
  padding: 3px 6px;
  border-radius: var(--md-shape-full, 9999px);
  background: var(--md-surface-container);
  border: 1px solid var(--hairline, rgba(23, 23, 27, 0.085));
}

.triad-dot {
  width: 10px;
  height: 10px;
  border-radius: 50%;
  border: 1.5px solid var(--md-surface-container-high);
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
  gap: 9px;
  padding: 10px;
  border-radius: 16px;
  background: var(--md-hero-glow, none), var(--md-surface-container);
  border: 1px solid color-mix(in srgb, var(--md-outline-variant) 70%, transparent);
  box-shadow: inset 0 1px 0 var(--md-specular-rim, rgba(255, 255, 255, 0.35));
}

.wallpaper-hero {
  position: relative;
  height: 78px;
  border-radius: 11px;
  overflow: hidden;
  background: var(--md-surface-container-highest);
  border: 1px solid var(--hairline, rgba(23, 23, 27, 0.085));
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
  background: linear-gradient(
    135deg,
    var(--md-primary-container) 0%,
    var(--md-surface-container-high) 52%,
    var(--md-tertiary-container) 100%
  );
}

.ambient-orb {
  position: absolute;
  border-radius: 50%;
  filter: blur(14px);
  opacity: 0.65;
  pointer-events: none;
}

.orb-1 {
  width: 68px;
  height: 68px;
  top: -18px;
  left: -10px;
  background: var(--md-primary);
}

.orb-2 {
  width: 60px;
  height: 60px;
  right: -12px;
  bottom: -16px;
  background: var(--md-tertiary);
}

.wallpaper-placeholder-icon {
  position: relative;
  width: 22px;
  height: 22px;
  color: var(--md-on-primary-container);
  opacity: 0.78;
}

.wallpaper-hero-overlay {
  position: absolute;
  inset: auto 0 0 0;
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 6px;
  padding: 5px 8px;
  background: linear-gradient(to top, rgba(10, 14, 16, 0.72), rgba(10, 14, 16, 0.12) 72%, transparent);
  color: #f4f7f6;
}

.wallpaper-source-pill {
  padding: 1px 7px;
  border-radius: var(--md-shape-full, 9999px);
  background: rgba(255, 255, 255, 0.18);
  backdrop-filter: blur(8px);
  font-size: 10.5px;
  font-weight: 640;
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
  gap: 6px;
}

.wallpaper-palette-block {
  display: flex;
  flex-direction: column;
  gap: 5px;
}

.palette-caption {
  font-size: 11px;
  font-weight: 600;
  color: var(--md-on-surface-variant);
}

.wallpaper-palette {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 6px;
}

.wallpaper-chip {
  width: 26px;
  height: 26px;
  min-height: 26px;
  padding: 0;
  border-radius: 50%;
  border: 2px solid rgba(255, 255, 255, 0.35);
  box-shadow: var(--md-elev-1);
  color: #ffffff;
  transition: transform 180ms var(--md-spring-spatial, ease), border-radius 240ms var(--md-spring-spatial, ease);
}

.wallpaper-chip:enabled:hover {
  transform: scale(1.14);
}

.wallpaper-chip.active {
  border-radius: 9px;
  border-color: var(--md-on-surface);
  transform: scale(1.08);
  box-shadow: 0 0 0 2px var(--md-surface-container), var(--md-elev-2);
}

.chip-check {
  width: 13px;
  height: 13px;
  filter: drop-shadow(0 1px 2px rgba(0, 0, 0, 0.5));
}

.wallpaper-error {
  padding: 5px 8px;
  border-radius: 8px;
  background: var(--md-error-container);
  color: var(--md-on-error-container);
  font-size: 11.5px;
  line-height: 1.4;
}

.custom-label {
  font-size: 12.5px;
}

.custom-hex {
  font-size: 12px;
}
</style>
