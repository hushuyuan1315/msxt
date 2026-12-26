<script setup vapor lang="ts">
import { computed, onMounted, onUnmounted, ref } from 'vue'
import { useRoute } from 'vue-router'
import BlogHeader from '@/components/BlogHeader.vue'
import BlogFooter from '@/components/BlogFooter.vue'
import AuthorCard from '@/components/AuthorCard.vue'
import PostTocCard from '@/components/PostTocCard.vue'
import BlogSearchModal from '@/components/BlogSearchModal.vue'

const route = useRoute()
const searchOpen = ref(false)
const isPost = computed(() => route.name === 'blog-post')

function onKeydown(event: KeyboardEvent) {
  if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === 'k') {
    event.preventDefault()
    searchOpen.value = !searchOpen.value
  } else if (event.key === 'Escape') {
    searchOpen.value = false
  }
}

onMounted(() => window.addEventListener('keydown', onKeydown))
onUnmounted(() => window.removeEventListener('keydown', onKeydown))
</script>

<template>
  <div class="vb-shell">
    <BlogHeader @open-search="searchOpen = true" />
    <main class="vb-main">
      <div class="vb-grid">
        <div class="vb-content"><RouterView /></div>
        <PostTocCard v-if="isPost" />
        <AuthorCard v-else />
      </div>
      <BlogFooter />
    </main>
    <BlogSearchModal :open="searchOpen" @close="searchOpen = false" />
  </div>
</template>
