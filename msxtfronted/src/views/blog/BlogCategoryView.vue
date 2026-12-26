<script setup vapor lang="ts">
import { computed, onMounted, ref } from 'vue'
import { api, type Category, type PostSummary } from '@/api'
import { formatNumber } from '@/utils/format'
import { settings, stats, tags } from '@/composables/useSite'

const cats = ref<Category[]>([])
const posts = ref<PostSummary[]>([])
const expanded = ref<Record<number, boolean>>({})
const loading = ref(true)

const allExpanded = computed(() => cats.value.length > 0 && cats.value.every((c) => expanded.value[c.id]))

const postsByCategory = computed(() => {
  const map: Record<string, PostSummary[]> = {}
  for (const p of posts.value) {
    const key = p.category_name || '未分类'
    if (!map[key]) map[key] = []
    map[key].push(p)
  }
  return map
})

function toggle(id: number) {
  expanded.value[id] = !expanded.value[id]
}

function toggleAll() {
  const next = !allExpanded.value
  const updated: Record<number, boolean> = {}
  for (const c of cats.value) updated[c.id] = next
  expanded.value = updated
}

onMounted(async () => {
  try {
    const [c, p] = await Promise.all([api.categories(), api.posts({ page_size: 100 })])
    cats.value = c
    posts.value = p.items
  } finally {
    loading.value = false
  }
})
</script>

<template>
  <div class="vb-card vb-archive-card">
    <div class="vb-archive-head">
      <h1>分类</h1>
      <p>{{ stats.categories }} 分类 × {{ stats.posts }} 文章 × {{ stats.tags }} 标签 × {{ formatNumber(stats.words || 0) }} 字</p>
      <button type="button" class="vb-expand-all" @click="toggleAll">
        {{ allExpanded ? '全部收起' : '全部展开' }}
      </button>
    </div>

    <div v-if="loading" class="vb-empty">加载中…</div>
    <ul v-else class="vb-cat-list">
      <li v-for="cat in cats" :key="cat.id" class="vb-cat-item">
        <div class="vb-cat-row">
          <RouterLink :to="`/blog/category/${cat.slug}`" class="vb-cat-name">{{ cat.name }}</RouterLink>
          <span class="vb-cat-count">{{ cat.post_count }}篇</span>
          <button
            type="button"
            class="vb-cat-plus"
            :class="{ open: expanded[cat.id] }"
            :aria-label="expanded[cat.id] ? '收起' : '展开'"
            @click="toggle(cat.id)"
          >+</button>
        </div>
        <div v-if="expanded[cat.id]" class="vb-cat-children">
          <RouterLink v-for="p in postsByCategory[cat.name] || []" :key="p.id" :to="`/blog/post/${p.slug}`">
            {{ p.title }}
          </RouterLink>
          <span v-if="!(postsByCategory[cat.name] || []).length" class="vb-muted">暂无文章</span>
        </div>
      </li>
    </ul>
    <div class="vb-archive-foot">{{ settings.site_subtitle }}</div>
  </div>
</template>
