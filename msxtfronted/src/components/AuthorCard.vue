<script setup vapor lang="ts">
import { computed, ref } from 'vue'
import type { Contact } from '@/api'
import { categories, contacts, notify, settings, stats } from '@/composables/useSite'

const avatar = computed(() => settings.value.author_avatar || '/icons/project-msxt.svg')
const bannerStyle = computed(() =>
  settings.value.author_banner
    ? { backgroundImage: `url("${settings.value.author_banner.replace(/"/g, '%22')}")` }
    : {},
)
const qrContact = ref<Contact | null>(null)
const copiedId = ref<number | null>(null)
let copyTimer: ReturnType<typeof setTimeout> | null = null

const icons: Record<string, string> = {
  github: '<svg viewBox="0 0 24 24" width="15" height="15" fill="currentColor"><path d="M12 .5a11.5 11.5 0 0 0-3.64 22.41c.58.1.79-.25.79-.56v-2.2c-3.2.7-3.88-1.36-3.88-1.36-.52-1.33-1.28-1.68-1.28-1.68-1.05-.72.08-.7.08-.7 1.16.08 1.77 1.19 1.77 1.19 1.03 1.77 2.7 1.26 3.36.96.1-.75.4-1.26.73-1.55-2.55-.29-5.24-1.28-5.24-5.68 0-1.25.45-2.28 1.18-3.08-.12-.29-.51-1.46.11-3.04 0 0 .96-.31 3.15 1.18A10.9 10.9 0 0 1 12 6.5c.98 0 1.96.13 2.88.39 2.19-1.49 3.15-1.18 3.15-1.18.62 1.58.23 2.75.11 3.04.74.8 1.18 1.83 1.18 3.08 0 4.41-2.69 5.39-5.25 5.67.41.36.78 1.06.78 2.14v3.17c0 .31.21.67.8.56A11.5 11.5 0 0 0 12 .5Z"/></svg>',
  email: '<svg viewBox="0 0 24 24" width="15" height="15" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><rect x="2" y="4" width="20" height="16" rx="2"/><path d="m22 7-10 6L2 7"/></svg>',
  wechat: '<svg viewBox="0 0 24 24" width="15" height="15" fill="currentColor"><path d="M8.5 3C4.9 3 2 5.5 2 8.6c0 1.8 1 3.4 2.5 4.4L4 15.5l2.5-1.3c.6.2 1.3.3 2 .3.3 0 .6 0 .9-.1A5.5 5.5 0 0 1 9 11.4C9 7.9 11.9 5 15.6 5c.2 0 .4 0 .6.1C15.3 3.8 12.1 3 8.5 3Zm-.2 4.4a.9.9 0 1 1 0 1.8.9.9 0 0 1 0-1.8Zm4.6 0a.9.9 0 1 1 0 1.8.9.9 0 0 1 0-1.8ZM16.5 9c-3 0-5.5 2-5.5 4.5S13.5 18 16.5 18c.6 0 1.2-.1 1.7-.3l2.3 1.2-.5-2.1c1.3-.9 2-2.2 2-3.6C22 11 19.6 9 16.5 9Zm-1.6 3.6a.8.8 0 1 1 0 1.6.8.8 0 0 1 0-1.6Zm3.2 0a.8.8 0 1 1 0 1.6.8.8 0 0 1 0-1.6Z"/></svg>',
  bilibili: '<svg viewBox="0 0 24 24" width="15" height="15" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="7" width="18" height="13" rx="3"/><path d="m8 3 3 4m5-4-3 4M8 12v3m8-3v3"/></svg>',
  link: '<svg viewBox="0 0 24 24" width="15" height="15" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M10 13a5 5 0 0 0 7.5.5l3-3a5 5 0 0 0-7-7l-1.7 1.7"/><path d="M14 11a5 5 0 0 0-7.5-.5l-3 3a5 5 0 0 0 7 7l1.7-1.7"/></svg>',
  image: '<svg viewBox="0 0 24 24" width="15" height="15" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="3" width="18" height="18" rx="2"/><circle cx="8.5" cy="8.5" r="1.5"/><path d="m21 15-5-5L5 21"/></svg>',
  text: '<svg viewBox="0 0 24 24" width="15" height="15" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><rect x="9" y="9" width="13" height="13" rx="2"/><path d="M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1"/></svg>',
}

function contactIcon(c: Contact): string {
  const label = c.label.toLowerCase()
  if (label.includes('github')) return icons.github!
  if (label.includes('mail') || label.includes('邮')) return icons.email!
  if (label.includes('微信') || label.includes('wechat')) return icons.wechat!
  if (label.includes('bilibili') || label.includes('b站')) return icons.bilibili!
  if (c.type === 'image') return icons.image!
  if (c.type === 'link') return icons.link!
  return icons.text!
}

async function copyValue(c: Contact) {
  try {
    await navigator.clipboard.writeText(c.value)
    copiedId.value = c.id
    if (copyTimer) clearTimeout(copyTimer)
    copyTimer = setTimeout(() => (copiedId.value = null), 1800)
    notify(`已复制${c.label}`, 'success')
  } catch {
    notify(`请手动复制：${c.value}`, 'error')
  }
}
</script>

<template>
  <aside class="vb-author-aside">
    <div class="vb-author-card">
      <div class="vb-author-banner" :style="bannerStyle" />
      <div class="vb-author-avatar-wrap">
        <img :src="avatar" :alt="settings.author_name" class="vb-author-avatar" />
      </div>
      <strong class="vb-author-name">{{ settings.author_name }}</strong>
      <p class="vb-author-bio">{{ settings.author_bio || settings.site_subtitle }}</p>

      <div class="vb-author-stats">
        <RouterLink to="/blog/timeline"><b>{{ stats.posts }}</b><span>日志</span></RouterLink>
        <RouterLink to="/blog/category"><b>{{ stats.categories }}</b><span>分类</span></RouterLink>
        <RouterLink to="/blog/tag"><b>{{ stats.tags }}</b><span>标签</span></RouterLink>
      </div>

      <div v-if="contacts.length" class="vb-author-socials">
        <template v-for="c in contacts" :key="c.id">
          <a
            v-if="c.type === 'link'"
            :href="c.value"
            target="_blank"
            rel="noopener noreferrer"
            class="vb-social-btn"
          >
            <span v-html="contactIcon(c)" />{{ c.label }}
          </a>
          <button
            v-else-if="c.type === 'image'"
            type="button"
            class="vb-social-btn"
            @click="qrContact = c"
          >
            <span v-html="contactIcon(c)" />{{ c.label }}
          </button>
          <button v-else type="button" class="vb-social-btn" @click="copyValue(c)">
            <span v-html="contactIcon(c)" />{{ copiedId === c.id ? '已复制' : c.label }}
          </button>
        </template>
      </div>

      <p class="vb-author-tagline">{{ settings.site_subtitle }}</p>

      <div v-if="categories.length" class="vb-author-cats">
        <div class="vb-author-cats-title">分类</div>
        <div class="vb-author-cats-list">
          <RouterLink v-for="cat in categories.slice(0, 10)" :key="cat.id" :to="`/blog/category/${cat.slug}`">
            {{ cat.name }}
          </RouterLink>
        </div>
      </div>
    </div>

    <Teleport to="body">
      <div v-if="qrContact" class="vb-qr-mask" @click.self="qrContact = null">
        <div class="vb-qr-card">
          <div class="vb-qr-head">
            <img :src="avatar" :alt="settings.author_name" />
            <strong>{{ settings.author_name }} · {{ qrContact.label }}</strong>
          </div>
          <img :src="qrContact.value" :alt="qrContact.label" class="vb-qr-image" />
          <p>扫码或长按识别添加 {{ qrContact.label }}</p>
          <button type="button" class="vb-qr-close" @click="qrContact = null">关闭</button>
        </div>
      </div>
    </Teleport>
  </aside>
</template>
