<script setup vapor lang="ts">
import { onMounted, ref } from 'vue'
import { api, type Tag } from '@/api'
import { stats, tags } from '@/composables/useSite'

const allTags = ref<Tag[]>([])
const loading = ref(true)

onMounted(async () => {
  try {
    allTags.value = tags.value.length ? tags.value : await api.tags()
  } finally {
    loading.value = false
  }
})
</script>

<template>
  <div class="vb-card vb-archive-card">
    <div class="vb-archive-head">
      <h1>标签</h1>
      <p>{{ stats.tags }} 标签 × {{ stats.posts }} 文章</p>
    </div>
    <div v-if="loading" class="vb-empty">加载中…</div>
    <div v-else-if="!allTags.length" class="vb-empty">暂无标签</div>
    <div v-else class="vb-tag-cloud">
      <RouterLink
        v-for="t in allTags"
        :key="t.name"
        :to="`/blog/tag/${encodeURIComponent(t.name)}`"
        class="vb-cloud-tag"
      >
        <span>{{ t.name }}</span>
        <sup>{{ t.count }}</sup>
      </RouterLink>
    </div>
  </div>
</template>
