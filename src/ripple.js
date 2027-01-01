// Material Design 3 Ink Ripple Directive (v-ripple)
// Supports pointer coordinate expansion, keyboard activation (Enter/Space),
// .center modifier, dynamic disable (v-ripple="false"), reduced-motion respect,
// and leak-proof cleanup.

const STATE_KEY = '__mdRippleState'
const EXPAND_FALLBACK_MS = 650
const FADE_DURATION_MS = 280

function isReducedMotion() {
  return (
    typeof window !== 'undefined' &&
    typeof window.matchMedia === 'function' &&
    window.matchMedia('(prefers-reduced-motion: reduce)').matches
  )
}

function isDisabled(el, opts) {
  if (opts.disabled) return true
  if (el.disabled) return true
  if (el.getAttribute('aria-disabled') === 'true') return true
  return false
}

function parseBinding(binding) {
  const val = binding?.value
  const modCenter = Boolean(binding?.modifiers?.center)
  if (val === false) {
    return { disabled: true, center: modCenter }
  }
  if (val && typeof val === 'object') {
    return {
      disabled: Boolean(val.disabled),
      center: modCenter || Boolean(val.center),
    }
  }
  return { disabled: false, center: modCenter }
}

function spawnWave(el, state, clientX, clientY, centered) {
  if (isReducedMotion() || isDisabled(el, state.opts)) return null

  const rect = el.getBoundingClientRect()
  if (rect.width <= 0 || rect.height <= 0) return null

  if (typeof window !== 'undefined' && window.getComputedStyle(el).position === 'static') {
    el.style.position = 'relative'
  }

  const w = rect.width
  const h = rect.height
  const x = centered ? w * 0.5 : Math.max(0, Math.min(w, clientX - rect.left))
  const y = centered ? h * 0.5 : Math.max(0, Math.min(h, clientY - rect.top))

  const radius = Math.hypot(Math.max(x, w - x), Math.max(y, h - y))
  const diameter = Math.max(12, Math.ceil(radius * 2))

  const wave = document.createElement('span')
  wave.className = 'md-ripple-wave'
  wave.setAttribute('aria-hidden', 'true')
  wave.style.width = `${diameter}px`
  wave.style.height = `${diameter}px`
  wave.style.left = `${x - diameter * 0.5}px`
  wave.style.top = `${y - diameter * 0.5}px`

  el.appendChild(wave)
  // Force initial scale(0) layout before activating expand transition
  void wave.offsetWidth
  wave.classList.add('is-active')

  const entry = {
    wave,
    released: false,
    removed: false,
    holdTimer: null,
    removeTimer: null,
  }

  const remove = () => {
    if (entry.removed) return
    entry.removed = true
    clearTimeout(entry.holdTimer)
    clearTimeout(entry.removeTimer)
    state.active.delete(entry)
    wave.remove()
  }

  const release = () => {
    if (entry.released || entry.removed) return
    entry.released = true
    clearTimeout(entry.holdTimer)
    wave.classList.add('is-fading')
    wave.addEventListener(
      'transitionend',
      (ev) => {
        if (ev.propertyName === 'opacity') remove()
      },
      { once: true },
    )
    entry.removeTimer = setTimeout(remove, FADE_DURATION_MS + 60)
  }

  entry.release = release
  entry.remove = remove
  entry.holdTimer = setTimeout(release, EXPAND_FALLBACK_MS)
  state.active.add(entry)
  return entry
}

export const vRipple = {
  mounted(el, binding) {
    if (typeof window === 'undefined') return
    el.classList.add('md-ripple-host')

    const state = {
      opts: parseBinding(binding),
      active: new Set(),
      pointerEntry: null,
      keyEntry: null,
      onPointerDown(e) {
        if (e.button !== 0) return
        if (state.pointerEntry) state.pointerEntry.release()
        state.pointerEntry = spawnWave(el, state, e.clientX, e.clientY, state.opts.center)
      },
      onPointerEnd() {
        if (state.pointerEntry) {
          state.pointerEntry.release()
          state.pointerEntry = null
        }
      },
      onKeyDown(e) {
        if (e.repeat) return
        if (e.key !== 'Enter' && e.key !== ' ') return
        if (state.keyEntry) state.keyEntry.release()
        state.keyEntry = spawnWave(el, state, 0, 0, true)
      },
      onKeyEnd() {
        if (state.keyEntry) {
          state.keyEntry.release()
          state.keyEntry = null
        }
      },
    }

    el.addEventListener('pointerdown', state.onPointerDown, { passive: true })
    el.addEventListener('pointerup', state.onPointerEnd, { passive: true })
    el.addEventListener('pointercancel', state.onPointerEnd, { passive: true })
    el.addEventListener('pointerleave', state.onPointerEnd, { passive: true })
    el.addEventListener('keydown', state.onKeyDown)
    el.addEventListener('keyup', state.onKeyEnd)
    el.addEventListener('blur', state.onKeyEnd)

    el[STATE_KEY] = state
  },

  updated(el, binding) {
    const state = el[STATE_KEY]
    if (state) {
      state.opts = parseBinding(binding)
    }
  },

  unmounted(el) {
    const state = el[STATE_KEY]
    if (!state) return
    el.removeEventListener('pointerdown', state.onPointerDown)
    el.removeEventListener('pointerup', state.onPointerEnd)
    el.removeEventListener('pointercancel', state.onPointerEnd)
    el.removeEventListener('pointerleave', state.onPointerEnd)
    el.removeEventListener('keydown', state.onKeyDown)
    el.removeEventListener('keyup', state.onKeyEnd)
    el.removeEventListener('blur', state.onKeyEnd)
    for (const entry of [...state.active]) {
      entry.remove()
    }
    el.classList.remove('md-ripple-host')
    delete el[STATE_KEY]
  },
}

export default vRipple
