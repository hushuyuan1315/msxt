<script setup vapor lang="ts">
import { ref, watch } from 'vue'
import { useRouter } from 'vue-router'
import { api, type PostSummary } from '@/api'
import { formatDate } from '@/utils/format'

const props = defineProps<{ open: boolean }>()
const emit = defineEmits<{ (e: 'close'): void }>()
const router = useRouter()
const query = ref('')
const results = ref<PostSummary[]>([])
const loading = ref(false)

let timer: ReturnType<typeof setTimeout> | null = null

watch(
  () => props.open,
  (isOpen) => {
    if (isOpen) {
      query.value = ''
      results.value = []
      setTimeout(() => {
        document.getElementById('vb-search-input')?.focus()
      }, 30)
    }
  },
)

watch(query, (q) => {
  if (timer) clearTimeout(timer)
  if (!q.trim()) {
    results.value = []
    return
  }
  timer = setTimeout(async () => {
    loading.value = true
    try {
      const res = await api.posts({ q: q.trim(), page_size: 8 })
      results.value = res.items
    } finally {
      loading.value = false
    }
  }, 180)
})

function submit() {
  const q = query.value.trim()
  if (!q) return
  emit('close')
  router.push(`/blog/search?q=${encodeURIComponent(q)}`)
}

function openPost(post: PostSummary) {
  emit('close')
  router.push(`/blog/post/${post.slug}`)
}
</script>

<template>
  <div v-if="open" class="vb-modal-mask" @click.self="emit('close')">
    <div class="vb-modal">
      <div class="vb-modal-input-row">
        <svg viewBox="0 0 24 24" width="20" height="20" fill="none" stroke="currentColor" stroke-width="2">
          <circle cx="11" cy="11" r="7" />
          <path d="m20 20-3.5-3.5" stroke-linecap="round" />
        </svg>
        <input
          id="vb-search-input"
          v-model="query"
          type="text"
          placeholder="搜索文章、标签或关键词…"
          @keydown.enter="submit"
          @keydown.esc="emit('close')"
        />
        <kbd>ESC</kbd>
      </div>
      <div class="vb-modal-body">
        <div v-if="loading" class="vb-modal-empty">搜索中…</div>
        <div v-else-if="!query.trim()" class="vb-modal-empty">输入关键词开始搜索，回车查看全部结果</div>
        <div v-else-if="!results.length" class="vb-modal-empty">没有找到相关文章</div>
        <button
          v-for="item in results"
          v-else
          :key="item.id"
          type="button"
          class="vb-modal-result"
          @click="openPost(item)"
        >
          <span class="vb-modal-result-title">{{ item.title }}</span>
          <span class="vb-modal-result-meta">{{ formatDate(item.published_at || item.created_at) }} · {{ item.category_name || '未分类' }}</span>
        </button>
      </div>
    </div>
  </div>
</template>
