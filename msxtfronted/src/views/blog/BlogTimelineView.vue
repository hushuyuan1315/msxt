<script setup vapor lang="ts">
import { computed, onMounted, ref } from 'vue'
import { api, type ArchiveGroup } from '@/api'
import { formatDate } from '@/utils/format'
import { stats } from '@/composables/useSite'

const groups = ref<ArchiveGroup[]>([])
const loading = ref(true)
const total = computed(() => groups.value.reduce((n, g) => n + g.count, 0))

onMounted(async () => {
  try {
    groups.value = await api.archive()
  } finally {
    loading.value = false
  }
})
</script>

<template>
  <div class="vb-card vb-archive-card">
    <div class="vb-archive-head">
      <h1>时间线</h1>
      <p>{{ total }} 篇文章，按时间倒序排列</p>
    </div>
    <div v-if="loading" class="vb-empty">加载中…</div>
    <div v-else-if="!groups.length" class="vb-empty">暂无归档</div>
    <div v-else class="vb-timeline">
      <section v-for="group in groups" :key="`${group.year}-${group.month}`" class="vb-timeline-group">
        <h2>{{ group.year }} 年 {{ Number(group.month) }} 月 <small>{{ group.count }} 篇</small></h2>
        <ul class="vb-link-list">
          <li v-for="post in group.posts" :key="post.slug">
            <span class="vb-timeline-date">{{ formatDate(post.published_at) }}</span>
            <RouterLink :to="`/blog/post/${post.slug}`" class="vb-link-title">{{ post.title }}</RouterLink>
            <span v-if="post.category_name" class="vb-link-meta">{{ post.category_name }}</span>
          </li>
        </ul>
      </section>
    </div>
    <div class="vb-archive-foot">{{ stats.posts }} 篇文章持续记录中</div>
  </div>
</template>
