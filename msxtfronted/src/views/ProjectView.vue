<script setup vapor lang="ts">
import { computed } from 'vue'
import ShortcutCard from '@/components/ShortcutCard.vue'
import { projects } from '@/composables/useSite'

const loading = computed(() => false)
</script>

<template>
  <div class="mt-subpage">
    <div class="mt-subpage-head">
      <h1>项目</h1>
      <p>一些正在打磨或已经落地的小作品</p>
    </div>
    <div class="mt-shortcuts-inner">
      <ShortcutCard v-for="project in projects" :key="project.id" :project="project" />
      <div v-if="loading" class="mt-empty">加载中…</div>
      <div v-else-if="!projects.length" class="mt-empty">暂无项目，可在后台添加</div>
    </div>
  </div>
</template>
