<script setup vapor lang="ts">
import { onMounted, ref, watch } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { api, type PostSummary } from '@/api'
import { formatDate } from '@/utils/format'

const route = useRoute()
const router = useRouter()
const input = ref(String(route.query.q || ''))
const results = ref<PostSummary[]>([])
const loading = ref(false)

async function search() {
  const q = input.value.trim()
  if (!q) {
    results.value = []
    return
  }
  loading.value = true
  try {
    const res = await api.posts({ q, page_size: 50 })
    results.value = res.items
  } finally {
    loading.value = false
  }
}

function submit() {
  router.replace({ path: '/blog/search', query: { q: input.value.trim() } })
  search()
}

onMounted(search)
watch(() => route.query.q, (q) => {
  input.value = String(q || '')
  search()
})
</script>

<template>
  <div class="vb-card vb-archive-card">
    <div class="vb-archive-head">
      <h1>搜索</h1>
      <p>{{ input ? `找到 ${results.length} 篇与「${input}」相关的结果` : '输入关键词查找文章' }}</p>
    </div>
    <form class="vb-search-form" @submit.prevent="submit">
      <input v-model="input" type="text" placeholder="搜索标题、摘要、标签或正文…" />
      <button type="submit" class="vb-search-submit">搜索</button>
    </form>
    <div v-if="loading" class="vb-empty">搜索中…</div>
    <ul v-else-if="results.length" class="vb-link-list">
      <li v-for="post in results" :key="post.id">
        <RouterLink :to="`/blog/post/${post.slug}`" class="vb-link-title">{{ post.title }}</RouterLink>
        <span class="vb-link-meta">{{ formatDate(post.published_at || post.created_at) }} · {{ post.category_name || '未分类' }}</span>
        <p class="vb-search-snippet">{{ post.summary }}</p>
      </li>
    </ul>
    <div v-else-if="input" class="vb-empty">没有找到相关文章</div>
  </div>
</template>
