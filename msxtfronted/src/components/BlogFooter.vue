<script setup vapor lang="ts">
import { computed, onMounted, onUnmounted, ref } from 'vue'
import { settings, stats } from '@/composables/useSite'

const now = ref(Date.now())
let timer: ReturnType<typeof setInterval> | null = null

// 真实运行时间：以站点首次初始化的 site_created_at 为准，不写死天数也不臆造小时
const uptime = computed(() => {
  const start = Date.parse(settings.value.site_created_at || '')
  if (!Number.isFinite(start) || now.value < start) return ''
  const mins = Math.floor((now.value - start) / 60000)
  const hours = Math.floor(mins / 60)
  const days = Math.floor(hours / 24)
  if (days > 0) return `本站已稳定运行 ${days} 天 ${hours % 24} 小时`
  if (hours > 0) return `本站已稳定运行 ${hours} 小时 ${mins % 60} 分钟`
  return `本站已稳定运行 ${Math.max(1, mins)} 分钟`
})

onMounted(() => {
  now.value = Date.now()
  timer = setInterval(() => { now.value = Date.now() }, 3600000)
})
onUnmounted(() => { if (timer) clearInterval(timer) })
</script>

<template>
  <footer class="vb-footer">
    <div v-if="settings.icp" class="vb-footer-line">{{ settings.icp }}</div>
    <div v-if="uptime" class="vb-footer-line">{{ uptime }}</div>
    <div class="vb-footer-line">Powered By Rust · Axum · Vue 3.6 Vapor · {{ stats.posts }} 篇文章</div>
  </footer>
</template>
