<script setup vapor lang="ts">
import { onMounted, onUnmounted, ref } from 'vue'
import { useRoute } from 'vue-router'
import {
  applyThemeColor,
  settings,
  theme,
  themeColor,
  themeColors,
  toggleTheme,
} from '@/composables/useSite'

const route = useRoute()
const paletteOpen = ref(false)
const navItems = [
  { label: '首页', to: '/' },
  { label: '项目', to: '/project' },
]

function isActive(to: string) {
  return to === '/' ? route.path === '/' : route.path.startsWith(to)
}

function chooseTheme(color: (typeof themeColors)[number]) {
  applyThemeColor(color)
  paletteOpen.value = false
}

function onDocumentClick() {
  paletteOpen.value = false
}

function onKeydown(e: KeyboardEvent) {
  if (e.key === 'Escape') paletteOpen.value = false
}

onMounted(() => {
  document.addEventListener('click', onDocumentClick)
  window.addEventListener('keydown', onKeydown)
})
onUnmounted(() => {
  document.removeEventListener('click', onDocumentClick)
  window.removeEventListener('keydown', onKeydown)
})
</script>

<template>
  <header class="mt-header">
    <RouterLink to="/" class="mt-logo-wrap">
      <img class="mt-logo" src="/icons/project-msxt.svg" alt="logo" />
      <span class="mt-site-title">{{ settings.site_title }}</span>
    </RouterLink>

    <nav class="mt-nav-pill" aria-label="主导航">
      <RouterLink
        v-for="item in navItems"
        :key="item.to"
        :to="item.to"
        class="mt-nav-item"
        :class="{ active: isActive(item.to) }"
      >
        {{ item.label }}
        <span v-if="isActive(item.to)" class="mt-nav-underline" />
      </RouterLink>

      <div class="mt-nav-tools">
        <button
          type="button"
          class="mt-icon-btn"
          :aria-expanded="paletteOpen"
          title="主题配色"
          @click.stop="paletteOpen = !paletteOpen"
        >
          <svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
            <circle cx="13.5" cy="6.5" r="0.8" fill="currentColor" />
            <circle cx="17.5" cy="10.5" r="0.8" fill="currentColor" />
            <circle cx="8.5" cy="7.5" r="0.8" fill="currentColor" />
            <circle cx="6.5" cy="12.5" r="0.8" fill="currentColor" />
            <path d="M12 2a10 10 0 1 0 0 20c1.1 0 2-.9 2-2 0-.5-.2-1-.5-1.3-.3-.4-.5-.8-.5-1.2 0-1.1.9-2 2-2h2.2A4.3 4.3 0 0 0 22 11.2C22 6 17.5 2 12 2Z" />
          </svg>
        </button>
        <div v-if="paletteOpen" class="mt-palette-menu" @click.stop>
          <div class="mt-palette-label">主题配色</div>
          <div class="mt-palette-colors">
            <button
              v-for="c in themeColors"
              :key="c.name"
              type="button"
              class="mt-color-dot"
              :class="{ active: themeColor.name === c.name }"
              :style="{ background: c.primary }"
              :title="c.label"
              @click="chooseTheme(c)"
            />
          </div>
          <div class="mt-palette-divider" />
          <button type="button" class="mt-mode-btn" @click="toggleTheme">
            <span>{{ theme === 'dark' ? '☀ 浅色模式' : '☾ 深色模式' }}</span>
          </button>
        </div>
      </div>
    </nav>
  </header>
</template>
