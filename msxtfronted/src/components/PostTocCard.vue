<script setup vapor lang="ts">
import { computed } from 'vue'
import { postToc, setActiveHeading, toggleTocBranch } from '@/composables/usePostToc'
import type { TocItem } from '@/utils/markdown'

const visible = computed(() => postToc.items.length > 0)
const activeIndex = computed(() => {
  const i = postToc.items.findIndex((item) => item.id === postToc.active)
  return i < 0 ? 0 : i
})
const progress = computed(() => `${Math.round(((activeIndex.value + 1) / postToc.items.length) * 100)}%`)

function hasChildren(index: number): boolean {
  const next = postToc.items[index + 1]
  return Boolean(next && next.level > postToc.items[index].level)
}
function isHidden(item: TocItem): boolean {
  // 若任意祖先层级被折叠，则隐藏该条目
  const idx = postToc.items.indexOf(item)
  for (let i = idx - 1; i >= 0; i -= 1) {
    if (postToc.items[i].level < item.level && postToc.collapsed.has(postToc.items[i].id)) return true
  }
  return false
}
function jump(id: string) {
  const el = document.getElementById(id)
  if (el) window.scrollTo({ top: el.getBoundingClientRect().top + window.scrollY - 80, behavior: 'smooth' })
  setActiveHeading(id)
  window.history.replaceState(null, '', `#${encodeURIComponent(id)}`)
}
</script>

<template>
  <div v-if="visible" id="toc-card" class="sticky">
    <div id="toc-container" class="bg-white card-shadow toc-panel">
      <div class="toc-heading">
        <button type="button" aria-label="目录">
          <svg width="17" height="17" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true">
            <path d="M3 6h.5M3 12h.5M3 18h.5M8 6h13M8 12h13M8 18h9" />
          </svg>
          目录
        </button>
        <small>{{ activeIndex + 1 }} / {{ postToc.items.length }}</small>
        <i aria-hidden="true" :style="{ width: progress }"></i>
      </div>
      <nav class="markdown-navigation" aria-label="目录">
        <div v-for="(item, idx) in postToc.items" :key="item.id" v-show="!isHidden(item)" class="toc-line">
          <button
            v-if="hasChildren(idx)"
            type="button"
            :aria-label="`${postToc.collapsed.has(item.id) ? '展开' : '收起'} ${item.text}`"
            :aria-expanded="!postToc.collapsed.has(item.id)"
            @click="toggleTocBranch(item.id)"
          >
            {{ postToc.collapsed.has(item.id) ? '▸' : '▾' }}
          </button>
          <a
            class="title-anchor"
            :class="[`title-level${item.level}`, { active: activeIndex === idx }]"
            :style="{ paddingInlineStart: `${(item.level - 0.2) * 0.8}rem` }"
            :href="`#${encodeURIComponent(item.id)}`"
            @click.prevent="jump(item.id)"
          >{{ item.text }}</a>
        </div>
      </nav>
    </div>
  </div>
</template>
