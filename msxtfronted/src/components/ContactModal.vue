<script setup vapor lang="ts">
import { onMounted, onUnmounted, ref, watch } from 'vue'
import type { Contact } from '@/api'
import { contacts, loadSite, notify } from '@/composables/useSite'

const props = defineProps<{ open: boolean }>()
const emit = defineEmits<{ close: [] }>()

const copiedId = ref<number | null>(null)
const preview = ref<Contact | null>(null)
let copyTimer: ReturnType<typeof setTimeout> | null = null

async function loadContacts() {
  // 匿名访客直接用静态快照，不产生 Worker 请求；管理员才刷新实时数据
  if (localStorage.getItem('msxt_admin_token')) await loadSite(true)
}

async function copyValue(contact: Contact) {
  try {
    if (navigator.clipboard?.writeText) {
      await navigator.clipboard.writeText(contact.value)
    } else {
      const ta = document.createElement('textarea')
      ta.value = contact.value
      ta.style.position = 'fixed'
      ta.style.opacity = '0'
      document.body.appendChild(ta)
      ta.select()
      document.execCommand('copy')
      ta.remove()
    }
    copiedId.value = contact.id
    if (copyTimer) clearTimeout(copyTimer)
    copyTimer = setTimeout(() => (copiedId.value = null), 1800)
  } catch {
    notify('复制失败，请手动选择文本', 'error')
  }
}

function onKeydown(e: KeyboardEvent) {
  if (e.key === 'Escape') {
    if (preview.value) preview.value = null
    else if (props.open) emit('close')
  }
}

watch(
  () => props.open,
  (open) => {
    if (open) loadContacts()
  },
)

onMounted(() => {
  window.addEventListener('keydown', onKeydown)
  if (
    props.open ||
    window.location.hash === '#contact' ||
    new URLSearchParams(window.location.search).get('contact') === '1'
  ) {
    loadContacts()
  }
})

onUnmounted(() => {
  window.removeEventListener('keydown', onKeydown)
  if (copyTimer) clearTimeout(copyTimer)
})

defineExpose({ loadContacts })
</script>

<template>
  <Teleport to="body">
    <div v-if="open" class="ct-backdrop" @click.self="emit('close')">
      <div class="ct-dialog" role="dialog" aria-modal="true" aria-label="联系方式">
        <div class="ct-head">
          <h2>联系方式</h2>
          <button type="button" class="ct-close" aria-label="关闭" @click="emit('close')">×</button>
        </div>
        <ul v-if="contacts.length" class="ct-list">
          <li v-for="c in contacts" :key="c.id" class="ct-item">
            <span class="ct-label">{{ c.label }}</span>
            <a
              v-if="c.type === 'link'"
              :href="c.value"
              target="_blank"
              rel="noopener noreferrer"
              class="ct-value ct-link"
            >{{ c.value }}</a>
            <button v-else-if="c.type === 'image'" type="button" class="ct-value ct-image-btn" @click="preview = c">
              <img :src="c.value" :alt="c.label" class="ct-thumb" /> 点击查看大图
            </button>
            <button v-else type="button" class="ct-value ct-copy-btn" @click="copyValue(c)">
              {{ c.value }}
            </button>
            <span v-if="c.type === 'text'" class="ct-copy">{{ copiedId === c.id ? '已复制' : '复制' }}</span>
          </li>
        </ul>
        <div v-else class="ct-empty">暂未配置联系方式</div>
      </div>
      <div v-if="preview" class="ct-preview-mask" @click.self="preview = null">
        <div class="ct-preview-card">
          <strong>{{ preview.label }}</strong>
          <img :src="preview.value" :alt="preview.label" />
          <button type="button" class="btn btn-ghost btn-sm" @click="preview = null">关闭</button>
        </div>
      </div>
    </div>
  </Teleport>
</template>
