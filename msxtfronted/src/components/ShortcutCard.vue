<script setup vapor lang="ts">
import { computed } from 'vue'
import type { Project } from '@/api'

const props = defineProps<{ project: Project }>()
const isInternal = computed(() => props.project.link.startsWith('/'))
</script>

<template>
  <article class="mt-card">
    <div class="mt-card-icon">
      <img v-if="project.icon_url" :src="project.icon_url" :alt="project.title" />
      <span v-else>{{ project.icon_text || '✦' }}</span>
    </div>
    <h3 class="mt-card-title">{{ project.title }}</h3>
    <p class="mt-card-desc">{{ project.description }}</p>
    <RouterLink
      v-if="isInternal"
      :to="project.link || '/blog'"
      class="mt-card-link"
    >
      {{ project.link_text || '查看详情' }}
      <svg viewBox="0 0 24 24" class="mt-arrow" fill="none" stroke="currentColor" stroke-width="2">
        <path stroke-linecap="round" stroke-linejoin="round" d="M14 5l7 7m0 0l-7 7m7-7H3" />
      </svg>
    </RouterLink>
    <a
      v-else
      :href="project.link || '#'"
      class="mt-card-link"
      target="_blank"
      rel="noopener noreferrer"
    >
      {{ project.link_text || '查看详情' }}
      <svg viewBox="0 0 24 24" class="mt-arrow" fill="none" stroke="currentColor" stroke-width="2">
        <path stroke-linecap="round" stroke-linejoin="round" d="M14 5l7 7m0 0l-7 7m7-7H3" />
      </svg>
    </a>
  </article>
</template>
