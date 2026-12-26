<script setup vapor lang="ts">
import { computed, onMounted } from 'vue'
import { useRoute } from 'vue-router'
import LandingHeader from '@/components/LandingHeader.vue'
import LandingFooter from '@/components/LandingFooter.vue'
import ForcePasswordModal from '@/views/admin/ForcePasswordModal.vue'
import { loadSite, toast, trackVisit, user } from '@/composables/useSite'
import { ADMIN_ENTRY } from '@/config'

const route = useRoute()
const bare = computed(() => Boolean(route.meta.bare))
const landing = computed(() => route.meta.layout === 'landing')
const forcePassword = computed(
  () =>
    Boolean(user.value?.must_change_password) &&
    route.path.startsWith(ADMIN_ENTRY) &&
    route.path !== `${ADMIN_ENTRY}/login`,
)

onMounted(() => {
  loadSite()
  trackVisit()
})
</script>

<template>
  <div class="app-shell" :class="{ 'is-bare': bare, 'layout-landing': landing }">
    <LandingHeader v-if="landing" />
    <main class="app-main">
      <RouterView />
    </main>
    <LandingFooter v-if="landing" />
    <div v-if="toast" class="toast" :class="`toast-${toast.type}`" role="status">
      {{ toast.text }}
    </div>
    <ForcePasswordModal v-if="forcePassword" />
  </div>
</template>
