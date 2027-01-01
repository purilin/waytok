// Pure-JS Material Design 3 Expressive Dynamic Color Engine (OKLCH perceptual math)

export const PRESET_SEEDS = [
  { id: 'forest', name: '森野翡翠', hex: '#146754' },
  { id: 'ocean', name: '深海蔚蓝', hex: '#1a6585' },
  { id: 'iris', name: '暮光鸢尾', hex: '#5f52a3' },
  { id: 'terracotta', name: '暖陶赤褐', hex: '#9c4328' },
  { id: 'amber', name: '琥珀暖金', hex: '#825500' },
  { id: 'rose', name: '绯红玫瑰', hex: '#984061' },
]

export const DEFAULT_SEED = PRESET_SEEDS[0].hex

const STORAGE_KEY = 'waytok.theme.v1'
const HEX_RE = /^#[0-9a-f]{6}$/i

const clamp = (v, min, max) => Math.min(max, Math.max(min, v))

export function normalizeHex(hex) {
  if (typeof hex !== 'string') return null
  const trimmed = hex.trim()
  if (HEX_RE.test(trimmed)) return trimmed.toLowerCase()
  if (/^#[0-9a-f]{3}$/i.test(trimmed)) {
    const [, r, g, b] = trimmed
    return `#${r}${r}${g}${g}${b}${b}`.toLowerCase()
  }
  return null
}

function srgbToLinear(c) {
  return c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4
}

function linearToSrgb(c) {
  return c <= 0.0031308 ? 12.92 * c : 1.055 * (c ** (1 / 2.4)) - 0.055
}

export function hexToRgb(hex) {
  const norm = normalizeHex(hex)
  if (!norm) return null
  return [
    parseInt(norm.slice(1, 3), 16),
    parseInt(norm.slice(3, 5), 16),
    parseInt(norm.slice(5, 7), 16),
  ]
}

export function rgbToHex(r, g, b) {
  const toByte = (v) => clamp(Math.round(v), 0, 255).toString(16).padStart(2, '0')
  return `#${toByte(r)}${toByte(g)}${toByte(b)}`
}

export function linearRgbToOklab(r, g, b) {
  const l = 0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b
  const m = 0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b
  const s = 0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b

  const l_ = Math.cbrt(l)
  const m_ = Math.cbrt(m)
  const s_ = Math.cbrt(s)

  return {
    L: 0.2104542553 * l_ + 0.7936177850 * m_ - 0.0040720468 * s_,
    a: 1.9779984951 * l_ - 2.4285922050 * m_ + 0.4505937099 * s_,
    b: 0.0259040371 * l_ + 0.7827717662 * m_ - 0.8086757660 * s_,
  }
}

export function oklabToLinearRgb(L, a, b) {
  const l_ = L + 0.3963377774 * a + 0.2158037573 * b
  const m_ = L - 0.1055613458 * a - 0.0638541728 * b
  const s_ = L - 0.0894841775 * a - 1.2914855480 * b

  const l = l_ * l_ * l_
  const m = m_ * m_ * m_
  const s = s_ * s_ * s_

  return [
    +4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
    -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
    -0.0041960863 * l - 0.7034186147 * m + 1.7076147010 * s,
  ]
}

export function hexToOklch(hex) {
  const rgb = hexToRgb(hex)
  if (!rgb) return { L: 0.45, C: 0.09, H: 168 }
  const { L, a, b } = linearRgbToOklab(
    srgbToLinear(rgb[0] / 255),
    srgbToLinear(rgb[1] / 255),
    srgbToLinear(rgb[2] / 255),
  )
  const C = Math.hypot(a, b)
  const H = C < 1e-6 ? 0 : ((Math.atan2(b, a) * 180) / Math.PI + 360) % 360
  return { L, C, H }
}

function inSrgbGamut(r, g, b) {
  const eps = 1e-5
  return r >= -eps && r <= 1 + eps && g >= -eps && g <= 1 + eps && b >= -eps && b <= 1 + eps
}

// Gamut-safe OKLCH -> sRGB hex conversion via binary search on chroma (preserves L and H)
export function oklchToHex(L, C, H) {
  const l = clamp(L, 0, 1)
  if (l <= 0.0005) return '#000000'
  if (l >= 0.9995) return '#ffffff'

  const rad = ((((H % 360) + 360) % 360) * Math.PI) / 180
  const cosH = Math.cos(rad)
  const sinH = Math.sin(rad)
  const targetC = Math.max(0, C)

  let rgb = oklabToLinearRgb(l, targetC * cosH, targetC * sinH)
  if (!inSrgbGamut(rgb[0], rgb[1], rgb[2])) {
    let lo = 0
    let hi = targetC
    for (let i = 0; i < 18; i++) {
      const mid = (lo + hi) * 0.5
      const test = oklabToLinearRgb(l, mid * cosH, mid * sinH)
      if (inSrgbGamut(test[0], test[1], test[2])) {
        lo = mid
      } else {
        hi = mid
      }
    }
    rgb = oklabToLinearRgb(l, lo * cosH, lo * sinH)
  }

  return rgbToHex(
    linearToSrgb(clamp(rgb[0], 0, 1)) * 255,
    linearToSrgb(clamp(rgb[1], 0, 1)) * 255,
    linearToSrgb(clamp(rgb[2], 0, 1)) * 255,
  )
}

export function relativeLuminance(hex) {
  const rgb = hexToRgb(hex)
  if (!rgb) return 0
  const r = srgbToLinear(rgb[0] / 255)
  const g = srgbToLinear(rgb[1] / 255)
  const b = srgbToLinear(rgb[2] / 255)
  return 0.2126 * r + 0.7152 * g + 0.0722 * b
}

export function contrastRatio(hexA, hexB) {
  const y1 = relativeLuminance(hexA)
  const y2 = relativeLuminance(hexB)
  const lighter = Math.max(y1, y2)
  const darker = Math.min(y1, y2)
  return (lighter + 0.05) / (darker + 0.05)
}

// Adjusts foreground lightness in OKLCH if needed so contrast >= minRatio
function ensureContrast(fgL, fgC, fgH, bgHex, minRatio, preferDarker) {
  let hex = oklchToHex(fgL, fgC, fgH)
  if (contrastRatio(hex, bgHex) >= minRatio) return hex
  let lo = preferDarker ? 0 : fgL
  let hi = preferDarker ? fgL : 1
  for (let i = 0; i < 16; i++) {
    const mid = (lo + hi) * 0.5
    const cand = oklchToHex(mid, fgC, fgH)
    if (contrastRatio(cand, bgHex) >= minRatio) {
      if (preferDarker) lo = mid
      else hi = mid
    } else {
      if (preferDarker) hi = mid
      else lo = mid
    }
  }
  return oklchToHex(preferDarker ? lo : hi, fgC, fgH)
}

export function generateScheme(seedHex = DEFAULT_SEED, dark = false) {
  const validSeed = normalizeHex(seedHex) || DEFAULT_SEED
  const { C: seedC, H: seedH } = hexToOklch(validSeed)

  const achromatic = seedC < 0.018
  const h1 = achromatic ? 168 : seedH
  const h2 = (h1 + 18) % 360
  const h3 = (h1 + 64) % 360
  const he = 26 // MD3 warm crimson error hue

  // Expressive MD3 tonal balance: rich primary/secondary/tertiary + tasteful surface tinting
  const c1 = achromatic ? 0.030 : clamp(seedC * 1.12, 0.095, 0.155)
  const c2 = achromatic ? 0.015 : clamp(c1 * 0.48, 0.040, 0.068)
  const c3 = achromatic ? 0.044 : clamp(c1 * 0.88, 0.075, 0.125)
  const cn = achromatic ? 0.004 : 0.0115
  const cnv = achromatic ? 0.008 : 0.022

  // M3 Expressive Fixed Roles (consistent across light and dark themes)
  const primaryFixed = oklchToHex(0.905, clamp(c1 * 0.58, 0.036, 0.080), h1)
  const primaryFixedDim = oklchToHex(0.81, clamp(c1 * 0.84, 0.070, 0.120), h1)
  const onPrimaryFixed = ensureContrast(0.22, c1 * 0.9, h1, primaryFixed, 7.5, true)
  const secondaryFixed = oklchToHex(0.912, c2 * 0.72, h2)
  const onSecondaryFixed = ensureContrast(0.24, c2 * 0.9, h2, secondaryFixed, 7.5, true)
  const tertiaryFixed = oklchToHex(0.908, clamp(c3 * 0.56, 0.036, 0.074), h3)
  const onTertiaryFixed = ensureContrast(0.24, c3 * 0.88, h3, tertiaryFixed, 7.5, true)

  if (!dark) {
    // Matte MD3 tonal surface progression
    const surface = oklchToHex(0.976, cn * 0.85, h1)
    const surfaceDim = oklchToHex(0.904, cn * 1.15, h1)
    const surfaceBright = oklchToHex(0.988, cn * 0.7, h1)
    const surfaceContainerLowest = '#ffffff'
    const surfaceContainerLow = oklchToHex(0.958, cn * 0.98, h1)
    const surfaceContainer = oklchToHex(0.940, cn * 1.10, h1)
    const surfaceContainerHigh = oklchToHex(0.918, cn * 1.22, h1)
    const surfaceContainerHighest = oklchToHex(0.892, cn * 1.32, h1)

    const onSurface = ensureContrast(0.19, cn * 1.5, h1, surfaceContainerHighest, 10.0, true)
    const onSurfaceVariant = ensureContrast(0.43, cnv, h1, surfaceContainerHighest, 4.8, true)
    const outline = oklchToHex(0.57, cnv * 1.05, h1)
    const outlineVariant = oklchToHex(0.835, cnv * 0.88, h1)

    const primary = ensureContrast(0.45, c1, h1, surface, 5.2, true)
    const onPrimary = ensureContrast(1.0, 0, h1, primary, 4.8, false)
    const primaryContainer = oklchToHex(0.902, clamp(c1 * 0.56, 0.034, 0.078), h1)
    const onPrimaryContainer = ensureContrast(0.24, c1 * 0.88, h1, primaryContainer, 7.5, true)

    const secondary = ensureContrast(0.47, c2, h2, surface, 4.8, true)
    const onSecondary = '#ffffff'
    const secondaryContainer = oklchToHex(0.912, c2 * 0.72, h2)
    const onSecondaryContainer = ensureContrast(0.25, c2 * 0.92, h2, secondaryContainer, 7.5, true)

    const tertiary = ensureContrast(0.46, c3, h3, surface, 4.8, true)
    const onTertiary = '#ffffff'
    const tertiaryContainer = oklchToHex(0.908, clamp(c3 * 0.56, 0.036, 0.074), h3)
    const onTertiaryContainer = ensureContrast(0.25, c3 * 0.88, h3, tertiaryContainer, 7.5, true)

    const error = ensureContrast(0.46, 0.165, he, surface, 5.2, true)
    const onError = '#ffffff'
    const errorContainer = oklchToHex(0.918, 0.054, he)
    const onErrorContainer = ensureContrast(0.26, 0.125, he, errorContainer, 7.5, true)

    const inverseSurface = oklchToHex(0.23, cn * 1.3, h1)
    const inverseOnSurface = ensureContrast(0.95, cn * 0.7, h1, inverseSurface, 10.0, false)
    const inversePrimary = ensureContrast(0.81, c1 * 0.84, h1, inverseSurface, 6.0, false)

    return {
      primary,
      onPrimary,
      primaryContainer,
      onPrimaryContainer,
      secondary,
      onSecondary,
      secondaryContainer,
      onSecondaryContainer,
      tertiary,
      onTertiary,
      tertiaryContainer,
      onTertiaryContainer,
      surface,
      surfaceDim,
      surfaceBright,
      surfaceTint: primary,
      surfaceContainerLowest,
      surfaceContainerLow,
      surfaceContainer,
      surfaceContainerHigh,
      surfaceContainerHighest,
      primaryFixed,
      primaryFixedDim,
      onPrimaryFixed,
      secondaryFixed,
      onSecondaryFixed,
      tertiaryFixed,
      onTertiaryFixed,
      onSurface,
      onSurfaceVariant,
      outline,
      outlineVariant,
      error,
      onError,
      errorContainer,
      onErrorContainer,
      inverseSurface,
      inverseOnSurface,
      inversePrimary,
      scrim: '#000000',
    }
  }

  // Dark Mode MD3 Expressive Matte Surface Scheme
  const surface = oklchToHex(0.148, cn * 1.05, h1)
  const surfaceDim = oklchToHex(0.125, cn * 1.00, h1)
  const surfaceBright = oklchToHex(0.305, cn * 1.3, h1)
  const surfaceContainerLowest = oklchToHex(0.112, cn * 0.95, h1)
  const surfaceContainerLow = oklchToHex(0.178, cn * 1.12, h1)
  const surfaceContainer = oklchToHex(0.208, cn * 1.20, h1)
  const surfaceContainerHigh = oklchToHex(0.244, cn * 1.26, h1)
  const surfaceContainerHighest = oklchToHex(0.284, cn * 1.32, h1)

  const onSurface = ensureContrast(0.925, cn * 0.88, h1, surfaceContainerHighest, 9.0, false)
  const onSurfaceVariant = ensureContrast(0.76, cnv * 0.95, h1, surfaceContainerHighest, 4.8, false)
  const outline = oklchToHex(0.58, cnv * 0.95, h1)
  const outlineVariant = oklchToHex(0.34, cnv * 0.92, h1)

  const primary = ensureContrast(0.81, clamp(c1 * 0.86, 0.072, 0.124), h1, surfaceContainer, 6.2, false)
  const onPrimary = ensureContrast(0.21, c1 * 0.82, h1, primary, 6.5, true)
  const primaryContainer = oklchToHex(0.34, clamp(c1 * 0.76, 0.044, 0.094), h1)
  const onPrimaryContainer = ensureContrast(0.92, c1 * 0.56, h1, primaryContainer, 7.5, false)

  const secondary = ensureContrast(0.80, c2 * 0.94, h2, surfaceContainer, 6.0, false)
  const onSecondary = ensureContrast(0.22, c2 * 0.85, h2, secondary, 6.5, true)
  const secondaryContainer = oklchToHex(0.33, c2 * 0.86, h2)
  const onSecondaryContainer = ensureContrast(0.91, c2 * 0.56, h2, secondaryContainer, 7.5, false)

  const tertiary = ensureContrast(0.81, clamp(c3 * 0.84, 0.064, 0.112), h3, surfaceContainer, 6.0, false)
  const onTertiary = ensureContrast(0.22, c3 * 0.80, h3, tertiary, 6.5, true)
  const tertiaryContainer = oklchToHex(0.34, clamp(c3 * 0.72, 0.048, 0.088), h3)
  const onTertiaryContainer = ensureContrast(0.92, c3 * 0.54, h3, tertiaryContainer, 7.5, false)

  const error = ensureContrast(0.80, 0.122, he, surfaceContainer, 6.0, false)
  const onError = ensureContrast(0.22, 0.12, he, error, 6.5, true)
  const errorContainer = oklchToHex(0.35, 0.112, he)
  const onErrorContainer = ensureContrast(0.92, 0.055, he, errorContainer, 7.5, false)

  const inverseSurface = oklchToHex(0.92, cn * 0.90, h1)
  const inverseOnSurface = ensureContrast(0.20, cn * 1.2, h1, inverseSurface, 10.0, true)
  const inversePrimary = ensureContrast(0.45, c1, h1, inverseSurface, 5.0, true)

  return {
    primary,
    onPrimary,
    primaryContainer,
    onPrimaryContainer,
    secondary,
    onSecondary,
    secondaryContainer,
    onSecondaryContainer,
    tertiary,
    onTertiary,
    tertiaryContainer,
    onTertiaryContainer,
    surface,
    surfaceDim,
    surfaceBright,
    surfaceTint: primary,
    surfaceContainerLowest,
    surfaceContainerLow,
    surfaceContainer,
    surfaceContainerHigh,
    surfaceContainerHighest,
    primaryFixed,
    primaryFixedDim,
    onPrimaryFixed,
    secondaryFixed,
    onSecondaryFixed,
    tertiaryFixed,
    onTertiaryFixed,
    onSurface,
    onSurfaceVariant,
    outline,
    outlineVariant,
    error,
    onError,
    errorContainer,
    onErrorContainer,
    inverseSurface,
    inverseOnSurface,
    inversePrimary,
    scrim: '#000000',
  }
}

export function schemeToCssVars(scheme, dark) {
  const isDark = typeof dark === 'boolean' ? dark : relativeLuminance(scheme.surface) < 0.2
  const vars = {}
  for (const [key, value] of Object.entries(scheme)) {
    const kebab = key.replace(/[A-Z]/g, (m) => `-${m.toLowerCase()}`)
    vars[`--md-${kebab}`] = value
  }
  // Expressive atmospheric depth, glow, glass & hairline tokens
  vars['--md-hero-glow'] =
    `radial-gradient(125% 95% at 10% 0%, color-mix(in srgb, ${scheme.primary} ${isDark ? '22%' : '14%'}, transparent) 0%, color-mix(in srgb, ${scheme.tertiary} ${isDark ? '14%' : '9%'}, transparent) 48%, transparent 100%)`
  vars['--md-accent-soft'] = `color-mix(in srgb, ${scheme.primary} ${isDark ? '18%' : '12%'}, transparent)`
  vars['--md-surface-glass'] = `color-mix(in srgb, ${isDark ? scheme.surfaceContainerHigh : scheme.surfaceContainerLowest} ${isDark ? '78%' : '82%'}, transparent)`
  vars['--md-specular-rim'] = isDark ? 'rgba(255, 255, 255, 0.11)' : 'rgba(255, 255, 255, 0.78)'
  vars['--surface-wash'] = `color-mix(in srgb, ${scheme.primary} ${isDark ? '16%' : '11%'}, transparent)`
  vars['--surface-hover'] = isDark ? 'rgba(255, 255, 255, 0.065)' : 'rgba(23, 23, 27, 0.048)'
  vars['--hairline'] = isDark ? 'rgba(255, 255, 255, 0.10)' : 'rgba(23, 23, 27, 0.085)'
  vars['--hairline-strong'] = isDark ? 'rgba(255, 255, 255, 0.16)' : 'rgba(23, 23, 27, 0.14)'

  // Legacy aliases mapped cleanly to authentic M3 tonal containers
  vars['--bg'] = scheme.surface
  vars['--panel'] = isDark ? scheme.surfaceContainerLow : scheme.surfaceContainerLowest
  vars['--soft'] = isDark ? scheme.surfaceContainer : scheme.surfaceContainerLow
  vars['--ink'] = scheme.onSurface
  vars['--sub'] = scheme.onSurfaceVariant
  vars['--accent'] = scheme.primary
  vars['--on'] = scheme.onPrimary
  vars['--tonal'] = scheme.primaryContainer
  vars['--deep'] = scheme.onPrimaryContainer
  vars['--line'] = scheme.outlineVariant
  vars['--danger'] = scheme.error
  vars['--violet'] = scheme.tertiaryContainer
  vars['--purple'] = scheme.onTertiaryContainer
  return vars
}

export function extractSeedFromPalette(hexList) {
  if (!Array.isArray(hexList) || hexList.length === 0) return DEFAULT_SEED
  let bestHex = null
  let bestScore = 0

  for (const raw of hexList) {
    const hex = normalizeHex(raw)
    if (!hex) continue
    const { L, C } = hexToOklch(hex)
    if (C < 0.032) continue
    if (L < 0.16 || L > 0.92) continue
    // Prefer balanced perceptual lightness and vibrant chroma
    const lightnessFit = Math.max(0.15, 1 - Math.abs(L - 0.54) / 0.48)
    const score = C * (0.3 + 0.7 * lightnessFit)
    if (score > bestScore) {
      bestScore = score
      bestHex = hex
    }
  }

  return bestHex || DEFAULT_SEED
}

export function extractSeedFromImageElement(img) {
  if (typeof document === 'undefined' || !img) return null
  try {
    const w = img.naturalWidth || img.width
    const h = img.naturalHeight || img.height
    if (!w || !h) return null

    const size = 32
    const canvas = document.createElement('canvas')
    canvas.width = size
    canvas.height = size
    const ctx = canvas.getContext('2d', { willReadFrequently: true })
    if (!ctx) return null
    ctx.drawImage(img, 0, 0, size, size)
    const { data } = ctx.getImageData(0, 0, size, size)

    const BUCKETS = 24
    const buckets = Array.from({ length: BUCKETS }, () => ({
      weight: 0,
      r: 0,
      g: 0,
      b: 0,
    }))

    for (let i = 0; i < data.length; i += 4) {
      if (data[i + 3] < 128) continue
      const r = data[i]
      const g = data[i + 1]
      const b = data[i + 2]
      const { L, C, H } = hexToOklch(rgbToHex(r, g, b))
      if (C < 0.035 || L < 0.18 || L > 0.90) continue
      const idx = Math.floor((H / 360) * BUCKETS) % BUCKETS
      const weight = C * (1.1 - Math.abs(L - 0.52))
      buckets[idx].weight += weight
      buckets[idx].r += r * weight
      buckets[idx].g += g * weight
      buckets[idx].b += b * weight
    }

    const candidates = buckets
      .filter((b) => b.weight > 0)
      .sort((a, b) => b.weight - a.weight)
      .slice(0, 6)
      .map((b) => rgbToHex(b.r / b.weight, b.g / b.weight, b.b / b.weight))

    return candidates.length ? extractSeedFromPalette(candidates) : DEFAULT_SEED
  } catch {
    return null
  }
}

function sanitizePalette(list) {
  if (!Array.isArray(list)) return []
  const seen = new Set()
  const out = []
  for (const raw of list) {
    const hex = normalizeHex(raw)
    if (hex && !seen.has(hex)) {
      seen.add(hex)
      out.push(hex)
      if (out.length >= 12) break
    }
  }
  return out
}

export function loadThemeState() {
  const fallback = {
    seed: DEFAULT_SEED,
    mode: 'system',
    dynamicFromPreview: false,
    dynamicFromWallpaper: false,
    wallpaperPath: '',
    wallpaperPalette: [],
    wallpaperSource: '',
  }
  if (typeof localStorage === 'undefined') return fallback
  try {
    const raw = localStorage.getItem(STORAGE_KEY)
    if (!raw) return fallback
    const parsed = JSON.parse(raw)
    const seed = normalizeHex(parsed?.seed) || DEFAULT_SEED
    const mode = ['system', 'light', 'dark'].includes(parsed?.mode) ? parsed.mode : 'system'
    const dynamicFromPreview = Boolean(parsed?.dynamicFromPreview)
    const dynamicFromWallpaper = Boolean(parsed?.dynamicFromWallpaper)
    const wallpaperPath = typeof parsed?.wallpaperPath === 'string' ? parsed.wallpaperPath : ''
    const wallpaperPalette = sanitizePalette(parsed?.wallpaperPalette)
    const wallpaperSource = typeof parsed?.wallpaperSource === 'string' ? parsed.wallpaperSource : ''
    return {
      seed,
      mode,
      dynamicFromPreview,
      dynamicFromWallpaper,
      wallpaperPath,
      wallpaperPalette,
      wallpaperSource,
    }
  } catch {
    return fallback
  }
}

export function saveThemeState(state) {
  if (typeof localStorage === 'undefined' || !state) return
  try {
    const payload = {
      seed: normalizeHex(state.seed) || DEFAULT_SEED,
      mode: ['system', 'light', 'dark'].includes(state.mode) ? state.mode : 'system',
      dynamicFromPreview: Boolean(state.dynamicFromPreview),
      dynamicFromWallpaper: Boolean(state.dynamicFromWallpaper),
      wallpaperPath: typeof state.wallpaperPath === 'string' ? state.wallpaperPath : '',
      wallpaperPalette: sanitizePalette(state.wallpaperPalette),
      wallpaperSource: typeof state.wallpaperSource === 'string' ? state.wallpaperSource : '',
    }
    localStorage.setItem(STORAGE_KEY, JSON.stringify(payload))
  } catch {
    // Ignore storage quota or privacy-mode errors
  }
}

let mediaCleanup = null

function resolveDarkMode(mode) {
  if (mode === 'dark') return true
  if (mode === 'light') return false
  if (typeof window !== 'undefined' && typeof window.matchMedia === 'function') {
    return window.matchMedia('(prefers-color-scheme: dark)').matches
  }
  return false
}

export function applyTheme(state = {}) {
  const seed = normalizeHex(state.seed) || DEFAULT_SEED
  const mode = ['system', 'light', 'dark'].includes(state.mode) ? state.mode : 'system'
  const dark = resolveDarkMode(mode)
  const scheme = generateScheme(seed, dark)
  const vars = schemeToCssVars(scheme, dark)

  if (typeof document !== 'undefined' && document.documentElement) {
    const root = document.documentElement
    for (const [prop, val] of Object.entries(vars)) {
      root.style.setProperty(prop, val)
    }
    root.dataset.theme = dark ? 'dark' : 'light'
    root.style.colorScheme = dark ? 'dark' : 'light'
  }

  if (mediaCleanup) {
    mediaCleanup()
    mediaCleanup = null
  }
  if (mode === 'system' && typeof window !== 'undefined' && typeof window.matchMedia === 'function') {
    const mq = window.matchMedia('(prefers-color-scheme: dark)')
    const onChange = () => applyTheme({ ...state, seed, mode })
    mq.addEventListener?.('change', onChange)
    mediaCleanup = () => mq.removeEventListener?.('change', onChange)
  }

  return { dark, seed, mode, scheme }
}
