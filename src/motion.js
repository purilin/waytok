// Material Design 3 Expressive Motion Primitives for Vue 3
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue'

export function prefersReducedMotion() {
  return (
    typeof window !== 'undefined' &&
    typeof window.matchMedia === 'function' &&
    window.matchMedia('(prefers-reduced-motion: reduce)').matches
  )
}

/**
 * Tracks the active item inside a container and produces GPU-composited
 * sliding indicator pill geometry (zero fly-in on initial mount/open).
 *
 * Returns `{ style, indicatorStyle, visible, ready, sync }` so callers can
 * bind either `:style="indicator.style"` or `:style="indicatorStyle"`.
 */
export function useSlidingIndicator(containerRef, activeSelector = '.active', axis = 'x') {
  const rect = ref({ left: 0, top: 0, width: 0, height: 0 })
  const visible = ref(false)
  const ready = ref(false)

  let hasMeasured = false
  let resizeObserver = null
  let mutationObserver = null
  let rafId = null
  let readyRafId = null

  function measure() {
    const container = containerRef.value
    if (!container) {
      visible.value = false
      hasMeasured = false
      ready.value = false
      return
    }

    const activeEl = container.querySelector(activeSelector)
    if (!activeEl) {
      visible.value = false
      return
    }

    let left = 0
    let top = 0
    let width = activeEl.offsetWidth
    let height = activeEl.offsetHeight

    if (activeEl.offsetParent === container) {
      left = activeEl.offsetLeft
      top = activeEl.offsetTop
    } else {
      const cRect = container.getBoundingClientRect()
      const aRect = activeEl.getBoundingClientRect()
      if (cRect.width > 0 && cRect.height > 0) {
        left = aRect.left - cRect.left + container.scrollLeft
        top = aRect.top - cRect.top + container.scrollTop
        if (!width) width = aRect.width
        if (!height) height = aRect.height
      }
    }

    if (width <= 0 || height <= 0) {
      visible.value = false
      return
    }

    rect.value = { left, top, width, height }
    visible.value = true

    if (!hasMeasured) {
      hasMeasured = true
      ready.value = false
      if (readyRafId) cancelAnimationFrame(readyRafId)
      readyRafId = requestAnimationFrame(() => {
        readyRafId = requestAnimationFrame(() => {
          ready.value = true
          readyRafId = null
        })
      })
    }
  }

  function sync() {
    if (typeof window === 'undefined') return
    if (rafId) cancelAnimationFrame(rafId)
    rafId = requestAnimationFrame(() => {
      rafId = null
      measure()
    })
  }

  function disconnectObservers() {
    resizeObserver?.disconnect()
    mutationObserver?.disconnect()
    resizeObserver = null
    mutationObserver = null
    if (rafId) {
      cancelAnimationFrame(rafId)
      rafId = null
    }
    if (readyRafId) {
      cancelAnimationFrame(readyRafId)
      readyRafId = null
    }
  }

  function attachObservers(el) {
    disconnectObservers()
    if (!el || typeof window === 'undefined') {
      visible.value = false
      hasMeasured = false
      ready.value = false
      return
    }

    if (typeof ResizeObserver !== 'undefined') {
      resizeObserver = new ResizeObserver(() => measure())
      resizeObserver.observe(el)
    }

    if (typeof MutationObserver !== 'undefined') {
      mutationObserver = new MutationObserver(() => sync())
      mutationObserver.observe(el, {
        attributes: true,
        attributeFilter: ['class', 'aria-selected', 'aria-pressed', 'disabled'],
        subtree: true,
        childList: true,
      })
    }

    measure()
    nextTick(() => measure())
  }

  watch(
    containerRef,
    (el) => {
      hasMeasured = false
      ready.value = false
      attachObservers(el)
    },
    { flush: 'post' },
  )

  onMounted(() => {
    if (containerRef.value) {
      attachObservers(containerRef.value)
    }
  })

  onBeforeUnmount(() => {
    disconnectObservers()
  })

  const indicatorStyle = computed(() => {
    const { left, top, width, height } = rect.value
    const tx = axis === 'y' ? left : left
    const ty = axis === 'x' ? top : top
    return {
      transform: `translate3d(${tx}px, ${ty}px, 0)`,
      width: `${width}px`,
      height: `${height}px`,
      opacity: visible.value ? '1' : '0',
      transition: ready.value ? undefined : 'none',
    }
  })

  return {
    style: indicatorStyle,
    indicatorStyle,
    visible,
    ready,
    sync,
  }
}

/**
 * Smooth height + opacity collapse/expand hooks for Vue <Transition v-bind="collapseHooks">.
 * Uses explicit done() callbacks with transitionend + safety fallback so blocks never stick.
 */
export function useCollapseHooks(durationMs = 260) {
  const clearInline = (el) => {
    el.style.height = ''
    el.style.opacity = ''
    el.style.overflow = ''
    el.style.transition = ''
    el.style.willChange = ''
  }

  const runTransition = (el, duration, done) => {
    let finished = false
    const finish = () => {
      if (finished) return
      finished = true
      clearTimeout(fallback)
      el.removeEventListener('transitionend', onEnd)
      done()
    }
    const onEnd = (e) => {
      if (e.target === el && e.propertyName === 'height') {
        finish()
      }
    }
    el.addEventListener('transitionend', onEnd)
    const fallback = setTimeout(finish, duration + 80)
  }

  return {
    css: false,
    onBeforeEnter(el) {
      if (prefersReducedMotion()) return
      el.style.height = '0px'
      el.style.opacity = '0'
      el.style.overflow = 'hidden'
      el.style.willChange = 'height, opacity'
    },
    onEnter(el, done) {
      if (prefersReducedMotion()) {
        clearInline(el)
        done()
        return
      }
      const targetHeight = el.scrollHeight
      if (targetHeight <= 0) {
        clearInline(el)
        done()
        return
      }
      void el.offsetHeight
      const opDur = Math.round(durationMs * 0.82)
      el.style.transition = `height ${durationMs}ms var(--md-ease-emphasized), opacity ${opDur}ms var(--md-ease-emphasized-decelerate)`
      el.style.height = `${targetHeight}px`
      el.style.opacity = '1'
      runTransition(el, durationMs, done)
    },
    onAfterEnter(el) {
      clearInline(el)
    },
    onEnterCancelled(el) {
      clearInline(el)
    },
    onBeforeLeave(el) {
      if (prefersReducedMotion()) return
      el.style.height = `${el.scrollHeight}px`
      el.style.opacity = '1'
      el.style.overflow = 'hidden'
      el.style.willChange = 'height, opacity'
    },
    onLeave(el, done) {
      if (prefersReducedMotion()) {
        clearInline(el)
        done()
        return
      }
      const leaveDur = Math.round(durationMs * 0.82)
      const opDur = Math.round(durationMs * 0.62)
      if (el.scrollHeight <= 0) {
        clearInline(el)
        done()
        return
      }
      void el.offsetHeight
      el.style.transition = `height ${leaveDur}ms var(--md-ease-emphasized), opacity ${opDur}ms var(--md-ease-emphasized-accelerate)`
      el.style.height = '0px'
      el.style.opacity = '0'
      runTransition(el, leaveDur, done)
    },
    onAfterLeave(el) {
      clearInline(el)
    },
    onLeaveCancelled(el) {
      clearInline(el)
    },
  }
}

/**
 * Locks a leaving <TransitionGroup> item's exact bounding geometry before
 * `.step-list-leave-active { position: absolute }` removes it from flow,
 * enabling smooth FLIP `.step-list-move` sibling glides with zero snap-jump.
 */
export function useFlipLeaveHook() {
  return function onBeforeLeave(el) {
    if (!el) return
    const { offsetLeft, offsetTop, offsetWidth, offsetHeight } = el
    el.style.left = `${offsetLeft}px`
    el.style.top = `${offsetTop}px`
    el.style.width = `${offsetWidth}px`
    el.style.height = `${offsetHeight}px`
  }
}
