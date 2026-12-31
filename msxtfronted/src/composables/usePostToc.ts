import { reactive } from 'vue'
import type { TocItem } from '@/utils/markdown'

/** 详情页与右侧目录栏共享的轻量状态，避免额外请求与多层 props 传递 */
export const postToc = reactive({
  items: [] as TocItem[],
  active: '',
  collapsed: new Set<string>(),
  activeLockedUntil: 0,
})

export function setPostToc(items: TocItem[]): void {
  postToc.items = items
  postToc.active = items[0]?.id || ''
  postToc.collapsed = new Set()
  postToc.activeLockedUntil = 0
}

export function clearPostToc(): void {
  postToc.items = []
  postToc.active = ''
  postToc.activeLockedUntil = 0
  stopHeadingTracking()
}

export function setActiveHeading(id: string, force = false): void {
  if (!force && performance.now() < postToc.activeLockedUntil) return
  postToc.active = id
}

export function toggleTocBranch(id: string): void {
  if (postToc.collapsed.has(id)) postToc.collapsed.delete(id)
  else postToc.collapsed.add(id)
}

const HEADING_OFFSET = 80
let trackingId: string | null = null
let trackingUntil = 0
let trackingLastTop = -1
let stableFrames = 0
let trackingRaf = 0

function onUserInput(): void {
  stopHeadingTracking()
  postToc.activeLockedUntil = 0
}

function detachUserInput(): void {
  window.removeEventListener('wheel', onUserInput)
  window.removeEventListener('touchmove', onUserInput)
  window.removeEventListener('keydown', onUserInput)
}

export function stopHeadingTracking(): void {
  if (trackingRaf) cancelAnimationFrame(trackingRaf)
  trackingRaf = 0
  trackingId = null
  detachUserInput()
}

function placeHeading(id: string): boolean {
  const el = document.getElementById(id)
  if (!el) return false
  const top = Math.max(0, el.getBoundingClientRect().top + window.scrollY - HEADING_OFFSET)
  // html 设置了 scroll-behavior: smooth，必须显式 instant 才能立即落位
  window.scrollTo({ top, behavior: 'instant' })
  trackingLastTop = top
  return true
}

function trackHeading(): void {
  if (!trackingId) return
  const el = document.getElementById(trackingId)
  if (performance.now() > trackingUntil || !el) {
    stopHeadingTracking()
    return
  }
  const desired = Math.max(0, el.getBoundingClientRect().top + window.scrollY - HEADING_OFFSET)
  if (Math.abs(desired - trackingLastTop) > 2) {
    window.scrollTo({ top: desired, behavior: 'instant' })
    trackingLastTop = desired
    stableFrames = 0
  } else {
    stableFrames += 1
    if (stableFrames > 15) {
      stopHeadingTracking()
      return
    }
  }
  trackingRaf = requestAnimationFrame(trackHeading)
}

/** 定位到标题，并在懒加载图片逐步撑开页面高度期间持续校正 */
export function scrollToHeading(id: string, options: { updateHash?: boolean; duration?: number } = {}): void {
  if (!placeHeading(id)) return
  trackingId = id
  trackingUntil = performance.now() + (options.duration ?? 2000)
  stableFrames = 0
  postToc.active = id
  postToc.activeLockedUntil = trackingUntil
  if (options.updateHash) window.history.replaceState(null, '', `#${encodeURIComponent(id)}`)
  if (trackingRaf) cancelAnimationFrame(trackingRaf)
  detachUserInput()
  window.addEventListener('wheel', onUserInput, { passive: true })
  window.addEventListener('touchmove', onUserInput, { passive: true })
  window.addEventListener('keydown', onUserInput, { passive: true })
  trackingRaf = requestAnimationFrame(trackHeading)
}
