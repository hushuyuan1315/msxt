<script setup vapor lang="ts">
import { computed } from 'vue'
import { settings, stats } from '@/composables/useSite'

const avatar = computed(() => settings.value.author_avatar || '/icons/project-msxt.svg')
const sourceHref = computed(() => settings.value.source_url || settings.value.github_url)
</script>

<template>
  <div class="vb-card vb-about-card">
    <div class="vb-about-profile">
      <img :src="avatar" :alt="settings.author_name" class="vb-about-avatar" />
      <h1>{{ settings.author_name }}</h1>
      <p class="vb-about-bio">{{ settings.author_bio || settings.site_subtitle }}</p>
      <div class="vb-author-stats" style="max-width: 300px; margin: 18px auto 0">
        <RouterLink to="/blog/timeline"><b>{{ stats.posts }}</b><span>日志</span></RouterLink>
        <RouterLink to="/blog/category"><b>{{ stats.categories }}</b><span>分类</span></RouterLink>
        <RouterLink to="/blog/tag"><b>{{ stats.tags }}</b><span>标签</span></RouterLink>
      </div>
    </div>
    <div class="vb-about-body">
      <h2>关于本站</h2>
      <p>{{ settings.site_subtitle }}</p>
      <p>这里记录技术探索、项目实践与一些代码之外的日常。后端由 Rust + Axum + SQLite 驱动，前端基于 Vue 3.6 Vapor Mode，无虚拟 DOM，力求安静、快捷、可持续。</p>
      <h2>技术栈</h2>
      <div class="vb-about-stack">
        <span>Rust</span><span>Axum</span><span>SQLite</span><span>Vue 3.6 Vapor</span><span>TypeScript</span><span>Vite</span>
      </div>
      <h2>联系</h2>
      <p>
        <a :href="sourceHref" target="_blank" rel="noopener noreferrer">GitHub</a>
        <span v-if="settings.email"> · <a :href="`mailto:${settings.email}`">{{ settings.email }}</a></span>
      </p>
    </div>
  </div>
</template>
