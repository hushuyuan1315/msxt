<script setup vapor lang="ts">
import { computed, onMounted, ref } from 'vue'
import BrandCard from '@/components/BrandCard.vue'
import ContactModal from '@/components/ContactModal.vue'
import ShortcutCard from '@/components/ShortcutCard.vue'
import { projects, settings } from '@/composables/useSite'

const contactOpen = ref(false)
const githubHref = computed(() => settings.value.github_url.trim() || settings.value.source_url || 'https://github.com')
const blogIsInternal = computed(() => (settings.value.blog_url || '/blog').startsWith('/'))

function scrollToShortcuts() {
  document.getElementById('shortcuts')?.scrollIntoView({ behavior: 'smooth' })
}

function openContact() {
  contactOpen.value = true
}

onMounted(() => {
  if (window.location.hash === '#contact' || new URLSearchParams(window.location.search).get('contact') === '1') {
    contactOpen.value = true
  }
})
</script>

<template>
  <div class="mt-page">
    <section class="mt-hero-wrap">
      <div class="mt-hero-inner">
        <div class="mt-hero-content">
          <p class="mt-greeting">
            {{ settings.hero_greeting }}
            <strong>{{ settings.hero_name }}</strong>
            <span class="mt-wave">{{ settings.hero_wave }}</span>
          </p>
          <h1 class="mt-title">{{ settings.hero_title }}</h1>
          <p class="mt-subtitle">{{ settings.hero_subtitle }}</p>

          <ul class="mt-socials">
            <li>
              <a :href="githubHref" target="_blank" rel="noreferrer" title="GitHub" aria-label="GitHub">
                <svg viewBox="0 0 24 24" width="24" height="24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round">
                  <circle cx="12" cy="12" r="10" />
                  <path d="M9 19c-4.3 1.4-4.3-2.5-6-3m12 5v-3.5c0-1 .1-1.4-.5-2 2.8-.3 5.5-1.4 5.5-6a4.6 4.6 0 0 0-1.3-3.2 4.2 4.2 0 0 0-.1-3.2s-1.1-.3-3.5 1.3a12.3 12.3 0 0 0-6.2 0C6.5 2.8 5.4 3.1 5.4 3.1a4.2 4.2 0 0 0-.1 3.2A4.6 4.6 0 0 0 4 9.5c0 4.6 2.7 5.7 5.5 6-.6.6-.6 1.2-.5 2V21" />
                </svg>
              </a>
            </li>
            <li>
              <button type="button" title="联系我" aria-label="联系我" @click="openContact">
                <svg viewBox="0 0 24 24" width="24" height="24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round">
                  <path d="M3 7a2 2 0 0 1 2-2h14a2 2 0 0 1 2 2v9a2 2 0 0 1-2 2H7l-4 3V7Z" />
                  <path d="M8 11h8" />
                </svg>
              </button>
            </li>
            <li>
              <RouterLink v-if="blogIsInternal" :to="settings.blog_url || '/blog'" title="博客" aria-label="博客">
                <svg viewBox="0 0 24 24" width="24" height="24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round">
                  <path d="M4 5.5A2.5 2.5 0 0 1 6.5 3H19v15H6.5A2.5 2.5 0 0 0 4 20.5V5.5Z" />
                  <path d="M4 17.5A2.5 2.5 0 0 1 6.5 15H19" />
                  <path d="M8 7.5h7M8 11h5" />
                </svg>
              </RouterLink>
              <a v-else :href="settings.blog_url" target="_blank" rel="noreferrer" title="博客" aria-label="博客">
                <svg viewBox="0 0 24 24" width="24" height="24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round">
                  <path d="M4 5.5A2.5 2.5 0 0 1 6.5 3H19v15H6.5A2.5 2.5 0 0 0 4 20.5V5.5Z" />
                  <path d="M4 17.5A2.5 2.5 0 0 1 6.5 15H19" />
                  <path d="M8 7.5h7M8 11h5" />
                </svg>
              </a>
            </li>
          </ul>
        </div>

        <BrandCard />
      </div>

      <div class="mt-hero-bottom">
        <small>{{ settings.hero_tagline }}</small>
        <button type="button" class="mt-scroll-cue" aria-label="向下浏览" @click="scrollToShortcuts">
          <svg viewBox="0 0 24 24" width="26" height="26" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round">
            <path d="M6 9l6 6 6-6" />
          </svg>
        </button>
      </div>
    </section>

    <section id="shortcuts" class="mt-shortcuts">
      <div class="mt-shortcuts-inner">
        <ShortcutCard v-for="project in projects" :key="project.id" :project="project" />
        <div v-if="!projects.length" class="mt-empty">暂无项目，可在后台添加</div>
      </div>
    </section>

    <ContactModal :open="contactOpen" @close="contactOpen = false" />
  </div>
</template>
