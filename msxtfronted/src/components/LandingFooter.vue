<script setup vapor lang="ts">
import { computed } from 'vue'
import { formatNumber } from '@/utils/format'
import { settings, stats } from '@/composables/useSite'

const sourceHref = computed(() => settings.value.source_url.trim())
const year = new Date().getFullYear()
</script>

<template>
  <footer class="mt-footer">
    <div class="mt-footer-inner">
      <div class="mt-footer-copy">
        © {{ year }} {{ settings.author_name }}.
        <a v-if="sourceHref" :href="sourceHref" target="_blank" rel="noopener noreferrer">本站源码</a>
      </div>
      <div class="mt-footer-stats" title="真实访客与访问次数统计">
        <span class="mt-stat-item">
          <svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="1.8">
            <circle cx="12" cy="8" r="4" />
            <path d="M4 21a8 8 0 0 1 16 0" stroke-linecap="round" />
          </svg>
          {{ formatNumber(stats.visitors) }}
        </span>
        <span class="mt-stat-sep">|</span>
        <span class="mt-stat-item">
          <svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="1.8">
            <path d="M2 12s3.5-7 10-7 10 7 10 7-3.5 7-10 7S2 12 2 12Z" />
            <circle cx="12" cy="12" r="3" />
          </svg>
          {{ formatNumber(stats.site_views) }}
        </span>
      </div>
    </div>
  </footer>
</template>
