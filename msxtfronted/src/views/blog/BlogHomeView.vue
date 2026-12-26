<script setup vapor lang="ts">
import { onMounted, ref, watch } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { api, type Paged, type PostSummary } from '@/api'
import { formatDate, formatNumber } from '@/utils/format'

const route = useRoute()
const router = useRouter()
const data = ref<Paged<PostSummary> | null>(null)
const loading = ref(true)

async function load() {
  const page = Number(route.query.page || 1)
  loading.value = true
  try {
    data.value = await api.posts({ page, page_size: 10 })
  } finally {
    loading.value = false
  }
}

function goPage(page: number) {
  router.push({ path: '/blog', query: page > 1 ? { page: String(page) } : {} })
}

onMounted(load)
watch(() => route.query.page, load)
</script>

<template>
  <div class="vb-home-list">
    <div v-if="loading" class="vb-empty">加载中…</div>
    <div v-else-if="!data?.items.length" class="vb-empty">还没有发布文章</div>
    <div v-else class="vb-article-list">
      <article v-for="post in data.items" :key="post.id" class="vb-article-item">
        <span class="vb-article-bookmark" aria-hidden="true">
          <svg viewBox="0 0 24 24" width="15" height="15" fill="currentColor">
            <path d="M5 3h14a1 1 0 0 1 1 1v17l-8-5-8 5V4a1 1 0 0 1 1-1Z" />
          </svg>
        </span>
        <div class="vb-article-meta">
          <span v-if="post.pinned" class="pinned-pill">置顶</span>
          <span v-else-if="post.featured" class="featured-pill">精选</span>
          <span>{{ formatDate(post.published_at || post.created_at) }}</span>
          <span v-if="post.category_name">· {{ post.category_name }}</span>
          <span>· {{ formatNumber(post.view_count) }} 阅读</span>
        </div>
        <RouterLink :to="`/blog/post/${post.slug}`" class="vb-article-title">{{ post.title }}</RouterLink>
        <p class="vb-article-summary">{{ post.summary }}</p>
        <div v-if="post.tags.length" class="vb-article-tags">
          <RouterLink v-for="tag in post.tags" :key="tag" :to="`/blog/tag/${encodeURIComponent(tag)}`" class="vb-tag-chip">
            #{{ tag }}
          </RouterLink>
        </div>
        <div class="vb-article-foot">
          <RouterLink :to="`/blog/post/${post.slug}`" class="vb-read-more">阅读全文 →</RouterLink>
        </div>
      </article>
    </div>

    <div v-if="data && data.total_pages > 1" class="vb-pager">
      <button type="button" :disabled="data.page <= 1" @click="goPage(data.page - 1)">上一页</button>
      <span>{{ data.page }} / {{ data.total_pages }}</span>
      <button type="button" :disabled="data.page >= data.total_pages" @click="goPage(data.page + 1)">下一页</button>
    </div>
  </div>
</template>
