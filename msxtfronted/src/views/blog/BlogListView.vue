<script setup vapor lang="ts">
import { computed, onMounted, ref, watch } from 'vue'
import { useRoute } from 'vue-router'
import { api, type PostSummary } from '@/api'
import { formatDate, formatNumber } from '@/utils/format'

const route = useRoute()
const items = ref<PostSummary[]>([])
const loading = ref(true)
const mode = computed(() => (route.meta.mode as string) || 'category')
const keyword = computed(() =>
  mode.value === 'tag'
    ? String(route.params.name || '')
    : String(route.params.slug || ''),
)

async function load() {
  loading.value = true
  try {
    const res = mode.value === 'tag'
      ? await api.posts({ tag: keyword.value, page_size: 100 })
      : await api.posts({ category: keyword.value, page_size: 100 })
    items.value = res.items
  } finally {
    loading.value = false
  }
}

onMounted(load)
watch(keyword, load)
</script>

<template>
  <div class="vb-card vb-archive-card">
    <div class="vb-archive-head">
      <h1>{{ mode === 'tag' ? `#${keyword}` : keyword }}</h1>
      <p>共 {{ items.length }} 篇文章</p>
    </div>
    <div v-if="loading" class="vb-empty">加载中…</div>
    <div v-else-if="!items.length" class="vb-empty">暂无文章</div>
    <ul v-else class="vb-link-list">
      <li v-for="post in items" :key="post.id">
        <RouterLink :to="`/blog/post/${post.slug}`" class="vb-link-title">{{ post.title }}</RouterLink>
        <span class="vb-link-meta">{{ formatDate(post.published_at || post.created_at) }} · {{ formatNumber(post.view_count) }} 阅读</span>
      </li>
    </ul>
  </div>
</template>
