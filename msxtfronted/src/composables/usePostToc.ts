import { reactive } from 'vue'
import type { TocItem } from '@/utils/markdown'

/** 详情页与右侧目录栏共享的轻量状态，避免额外请求与多层 props 传递 */
export const postToc = reactive({
  items: [] as TocItem[],
  active: '',
  collapsed: new Set<string>(),
})

export function setPostToc(items: TocItem[]): void {
  postToc.items = items
  postToc.active = items[0]?.id || ''
  postToc.collapsed = new Set()
}

export function clearPostToc(): void {
  postToc.items = []
  postToc.active = ''
}

export function setActiveHeading(id: string): void {
  postToc.active = id
}

export function toggleTocBranch(id: string): void {
  if (postToc.collapsed.has(id)) postToc.collapsed.delete(id)
  else postToc.collapsed.add(id)
}
