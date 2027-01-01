import { onBeforeUnmount, ref, watch } from 'vue'
import { invoke } from '@tauri-apps/api/core'

const decoder = new TextDecoder()

export function parseFrame(buffer) {
  const length = new DataView(buffer).getUint32(0, true)
  if (length + 4 >= buffer.byteLength) throw new Error('实时画面数据不完整')
  const metadata = JSON.parse(decoder.decode(new Uint8Array(buffer, 4, length)))
  const jpeg = new Blob([new Uint8Array(buffer, length + 4)], { type: 'image/jpeg' })
  return { ...metadata, url: URL.createObjectURL(jpeg) }
}

export function useLivePreview(frame, payload, reportError) {
  const live = ref(false)
  const fps = ref(0)
  const freezing = ref(false)
  let session
  let pending = Promise.resolve()
  let disposed = false
  let liveUrl

  function releaseUrl() {
    if (liveUrl) URL.revokeObjectURL(liveUrl)
    liveUrl = null
  }

  watch(() => frame.value?.url, (url) => {
    if (url !== liveUrl) releaseUrl()
  }, { flush: 'post' })

  // Serialize shutdown behind the in-flight capture so inspect sees its original pixels.
  function stop(freeze = true) {
    if (!session) return pending
    const previous = session
    session = null
    live.value = false
    clearTimeout(previous.timer)
    if (!previous.capture) return pending
    const { display } = previous
    freezing.value = freeze
    // A hidden webview may suspend image decoding. Only wait for IPC here.
    if (!freeze) {
      pending = invoke('live_stop').catch(reportError)
      return pending
    }
    pending = previous.capture.then(() => true, () => false).then(async (hasFrame) => {
      await invoke('live_stop').catch(reportError)
      if (!freeze || !hasFrame || disposed || display !== payload().display) return
      const still = await invoke('inspect', { display, reuseFrame: true, trigger: null, offsets: [] })
      if (!disposed && display === payload().display) frame.value = still
    }).catch(reportError).finally(() => { freezing.value = false })
    return pending
  }

  async function start() {
    if (session || disposed) return
    const current = { display: payload().display }
    session = current
    live.value = true
    fps.value = 0
    await pending
    if (current !== session) return
    let since = performance.now()
    let count = 0

    async function tick() {
      const startTime = performance.now()
      let next
      try {
        current.capture = invoke('live_frame', payload())
        const bytes = await current.capture
        if (current !== session) return
        next = parseFrame(bytes)
        const image = new Image()
        image.src = next.url
        await image.decode()
        if (current !== session) return
        const oldUrl = liveUrl
        if (oldUrl) requestAnimationFrame(() => URL.revokeObjectURL(oldUrl))
        liveUrl = next.url
        frame.value = next
        count++
        const now = performance.now()
        if (now - since >= 1000) {
          fps.value = Math.round(count * 1000 / (now - since))
          count = 0
          since = now
        }
        current.timer = setTimeout(tick, Math.ceil(1000 / 30 - (now - startTime)))
      } catch (error) {
        if (current === session) {
          reportError(error)
          stop(false)
        }
      } finally {
        if (next && next.url !== liveUrl) URL.revokeObjectURL(next.url)
      }
    }
    tick()
  }

  onBeforeUnmount(() => {
    disposed = true
    stop(false)
    releaseUrl()
  })

  return { live, fps, freezing, start, stop }
}
