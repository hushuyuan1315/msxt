<script setup vapor lang="ts">
import { computed } from 'vue'
import { useRoute } from 'vue-router'
import { categories, settings, theme, toggleTheme } from '@/composables/useSite'

defineEmits<{ (e: 'open-search'): void }>()
const route = useRoute()
const menuItems = [
  { label: '首页', to: '/blog' },
  { label: '标签', to: '/blog/tag' },
  { label: '分类', to: '/blog/category' },
  { label: '时间线', to: '/blog/timeline' },
  { label: '关于', to: '/blog/about' },
  { label: '主页', to: '/' },
]
const activeMenu = computed(() => {
  if (route.path === '/blog' || route.path.startsWith('/blog/post')) return '/blog'
  const found = menuItems.find((m) => m.to !== '/' && m.to !== '/blog' && route.path.startsWith(m.to))
  return found?.to || ''
})
</script>

<template>
  <header class="vb-header">
    <div class="vb-nav-row">
      <RouterLink to="/" class="vb-site-name">{{ settings.site_title }}</RouterLink>
      <nav class="vb-menu" aria-label="博客导航">
        <RouterLink
          v-for="item in menuItems"
          :key="item.to"
          :to="item.to"
          class="vb-menu-item"
          :class="{ active: activeMenu === item.to }"
        >
          {{ item.label }}
        </RouterLink>
      </nav>
      <div class="vb-actions">
        <button type="button" class="vb-search-btn" title="搜索 (Ctrl+K)" @click="$emit('open-search')">
          <svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round">
            <circle cx="11" cy="11" r="7" />
            <path d="m20 20-3.5-3.5" />
          </svg>
          <kbd>Ctrl + K</kbd>
        </button>
        <button type="button" class="vb-icon-btn" :title="theme === 'dark' ? '切换浅色' : '切换深色'" @click="toggleTheme">
          <svg v-if="theme === 'dark'" viewBox="0 0 24 24" width="19" height="19" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round">
            <circle cx="12" cy="12" r="4" />
            <path d="M12 2v2m0 16v2M4.9 4.9l1.4 1.4m11.4 11.4 1.4 1.4M2 12h2m16 0h2M4.9 19.1l1.4-1.4M17.7 6.3l1.4-1.4" />
          </svg>
          <svg v-else viewBox="0 0 24 24" width="19" height="19" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
            <path d="M21 12.8A9 9 0 1 1 11.2 3a7 7 0 0 0 9.8 9.8Z" />
          </svg>
        </button>
      </div>
    </div>
    <div v-if="categories.length" class="vb-submenu">
      <div class="vb-submenu-inner">
        <RouterLink
          v-for="cat in categories"
          :key="cat.id"
          :to="`/blog/category/${cat.slug}`"
          class="vb-submenu-item"
          :class="{ active: route.params.slug === cat.slug }"
        >
          {{ cat.name }}
        </RouterLink>
      </div>
    </div>
  </header>
</template>
