<script setup vapor lang="ts">
import { computed, onMounted, ref } from 'vue'
import { api, loadSnapshot, type MediaItem } from '@/api'
import { notify } from '@/composables/useSite'
import { uploadFileSmart, type UploadProgress } from '@/utils/transfer'

const emit = defineEmits<{ pick: [url: string] }>()

const items = ref<MediaItem[]>([])
const loading = ref(false)
const uploading = ref(false)
const dragging = ref(false)
const keyword = ref('')
const pageSize = ref(24)
const inputRef = ref<HTMLInputElement | null>(null)
const copiedName = ref('')
const previewUrl = ref('')
const attachmentsOpen = ref(false)
const unusedOnly = ref(false)
const unusedSet = ref<Set<string>>(new Set())
const selected = ref<Set<string>>(new Set())
const scanning = ref(false)
const deleting = ref(false)
const progress = ref<UploadProgress | null>(null)
const currentFile = ref('')

const images = computed(() => filtered.value.filter((i) => i.kind === 'image'))
const attachments = computed(() => filtered.value.filter((i) => i.kind !== 'image'))
const deleteLabel = computed(() =>
  selected.value.size
    ? `删除选中 (${selected.value.size})`
    : `删除全部未引用 (${unusedSet.value.size})`,
)
const filtered = computed(() => {
  const q = keyword.value.trim().toLowerCase()
  let list = items.value
  if (q) list = list.filter((i) => i.name.toLowerCase().includes(q) || i.url.toLowerCase().includes(q))
  if (unusedOnly.value) list = list.filter((i) => unusedSet.value.has(i.name))
  return list
})
const shownImages = computed(() => images.value.slice(0, pageSize.value))
const shownAttachments = computed(() => attachments.value.slice(0, pageSize.value))

async function load() {
  loading.value = true
  try {
    items.value = await api.media()
  } catch (e) {
    notify(e instanceof Error ? e.message : '加载文件管理失败', 'error')
  } finally {
    loading.value = false
  }
}

async function uploadFiles(files: FileList | File[]) {
  const list = Array.from(files)
  if (!list.length) return
  uploading.value = true
  let ok = 0
  // 优先小文件（缩略图先可见），大文件走分片并行与断点续传
  const ordered = [...list].sort((a, b) => a.size - b.size)
  for (const file of ordered) {
    currentFile.value = file.name
    try {
      const res = await uploadFileSmart(file, {
        priority: 'normal',
        onProgress: (p) => { progress.value = p },
      })
      ok += 1
      if (res.instant) notify(`${file.name} 秒传命中，0 分片上传`, 'success')
    } catch (e) {
      notify(`${file.name}：${e instanceof Error ? e.message : '上传失败'}`, 'error')
    }
  }
  uploading.value = false
  progress.value = null
  currentFile.value = ''
  if (inputRef.value) inputRef.value.value = ''
  await load()
  if (ok) notify(`成功上传 ${ok} 个文件`, 'success')
}

function downloadUrl(item: MediaItem): string {
  const name = item.url.startsWith('/uploads/') ? item.url.slice('/uploads/'.length) : item.name
  return `/api/media/file?name=${encodeURIComponent(name)}&download=1`
}

function formatSpeed(bps: number): string {
  if (!bps) return ''
  if (bps < 1024 * 1024) return `${Math.round(bps / 1024)} KB/s`
  return `${(bps / 1024 / 1024).toFixed(1)} MB/s`
}

function onSelect(event: Event) {
  const input = event.target as HTMLInputElement
  if (input.files?.length) uploadFiles(input.files)
}

function onDrop(event: DragEvent) {
  dragging.value = false
  if (event.dataTransfer?.files?.length) uploadFiles(event.dataTransfer.files)
}

async function remove(item: MediaItem) {
  if (!confirm(`确定删除文件「${item.name}」吗？删除后不可恢复。`)) return
  try {
    await api.deleteMedia(item.name)
    items.value = items.value.filter((i) => i.name !== item.name)
    if (previewUrl.value === item.url) previewUrl.value = ''
    notify('文件已删除', 'success')
  } catch (e) {
    notify(e instanceof Error ? e.message : '删除失败', 'error')
  }
}

async function copyText(text: string, tip: string) {
  const full = text.startsWith('/') ? `${window.location.origin}${text}` : text
  try {
    await navigator.clipboard.writeText(full)
    copiedName.value = tip
    setTimeout(() => (copiedName.value = ''), 1600)
    notify(`${tip}已复制`, 'success')
  } catch {
    notify('复制失败', 'error')
  }
}

function toggleSelect(name: string) {
  const next = new Set(selected.value)
  if (next.has(name)) next.delete(name)
  else next.add(name)
  selected.value = next
}

function exitUnusedMode() {
  unusedOnly.value = false
  unusedSet.value = new Set()
  selected.value = new Set()
}

/** 批量删除未引用文件：有勾选删选中，无勾选删全部未引用 */
async function deleteUnused() {
  const targets = selected.value.size
    ? items.value.filter((i) => selected.value.has(i.name) && unusedSet.value.has(i.name))
    : items.value.filter((i) => unusedSet.value.has(i.name))
  if (!targets.length) {
    notify('没有可删除的未引用文件', 'error')
    return
  }
  const scope = selected.value.size ? `选中的 ${targets.length} 个` : `全部 ${targets.length} 个`
  const preview = targets.slice(0, 8).map((t) => `· ${t.name}`).join('\n')
  if (!confirm(`确定删除${scope}未引用文件吗？删除后不可恢复。\n\n${preview}${targets.length > 8 ? '\n…' : ''}`)) return
  deleting.value = true
  let ok = 0
  let fail = 0
  try {
    for (const item of targets) {
      try {
        await api.deleteMedia(item.name)
        items.value = items.value.filter((i) => i.name !== item.name)
        const rest = new Set(unusedSet.value)
        rest.delete(item.name)
        unusedSet.value = rest
        if (previewUrl.value === item.url) previewUrl.value = ''
        ok += 1
      } catch {
        fail += 1
      }
    }
  } finally {
    deleting.value = false
    selected.value = new Set()
  }
  notify(fail ? `已删除 ${ok} 个，${fail} 个失败` : `已删除 ${ok} 个未引用文件`, fail ? 'error' : 'success')
}

/** 实时扫描全部文章（含草稿）、模板与站点设置，避免旧快照漏判导致误删 */
async function findUnused() {
  scanning.value = true
  selected.value = new Set()
  try {
    const [list, templates, snap] = await Promise.all([api.adminPosts(), api.templates(), loadSnapshot()])
    let text = [
      ...(snap?.posts || []).map((p) => p.content || ''),
      ...templates.map((t) => t.content || ''),
      JSON.stringify(snap?.settings || {}),
    ].join('\n')
    for (const p of list) {
      let full
      try {
        full = await api.adminPost(p.id)
      } catch {
        notify('读取文章正文失败，已中止扫描以避免误删', 'error')
        return
      }
      text += '\n' + (full.content || '') + '\n' + (full.cover_url || '')
    }
    const unused = new Set<string>()
    for (const item of items.value) {
      if (!text.includes(item.url) && !text.includes(item.name)) unused.add(item.name)
    }
    unusedSet.value = unused
    unusedOnly.value = true
    attachmentsOpen.value = true
    notify(`扫描完成：发现 ${unused.size} 个未引用文件`, 'success')
  } catch (e) {
    notify(e instanceof Error ? e.message : '扫描失败', 'error')
  } finally {
    scanning.value = false
  }
}

function extLabel(name: string): string {
  return (name.split('.').pop() || 'FILE').toUpperCase().slice(0, 5)
}

function formatSize(bytes: number): string {
  if (!bytes) return '—'
  if (bytes < 1024) return `${bytes} B`
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`
  return `${(bytes / 1024 / 1024).toFixed(2)} MB`
}

onMounted(load)
defineExpose({ load })
</script>

<template>
  <div
    class="ml-root"
    :class="{ 'ml-drag': dragging }"
    @dragover.prevent="dragging = true"
    @dragleave.prevent="dragging = false"
    @drop.prevent="onDrop"
  >
    <div class="ml-toolbar">
      <div class="ml-toolbar-left">
        <button type="button" class="btn btn-primary" :disabled="uploading" @click="inputRef?.click()">
          {{ uploading ? '上传中…' : '＋ 上传文件' }}
        </button>
        <button type="button" class="btn btn-ghost" :disabled="scanning" @click="findUnused">
          {{ scanning ? '扫描中…' : '查找未引用的文件' }}
        </button>
        <button v-if="unusedOnly" type="button" class="btn btn-danger" :disabled="deleting" @click="deleteUnused">
          {{ deleting ? '删除中…' : deleteLabel }}
        </button>
        <span class="muted" style="font-size: 12.5px">支持图片、MP4、PDF、ZIP、DOCX、XLSX、PPTX 等，可直接拖拽上传并在文章中引用</span>
      </div>
      <input
        ref="inputRef"
        type="file"
        multiple
        accept="image/*,video/*,audio/*,.pdf,.zip,.doc,.docx,.xls,.xlsx,.ppt,.pptx,.txt,.json,.md,.csv"
        hidden
        @change="onSelect"
      />
      <input v-model="keyword" class="ml-search" placeholder="按文件名或 URL 检索…" />
    </div>

    <div v-if="dragging" class="ml-drop-hint">松开鼠标即可上传文件</div>

    <div v-if="unusedOnly" class="ml-unused-bar">
      <span>未引用模式：共 {{ unusedSet.size }} 个{{ selected.size ? `，已勾选 ${selected.size} 个（点删除仅删选中）` : '（未勾选时点删除将删除全部未引用）' }}</span>
      <button type="button" class="btn btn-ghost btn-sm" @click="exitUnusedMode">显示全部</button>
    </div>

    <div v-if="uploading && progress" class="ml-transfer">
      <div class="ml-transfer-head">
        <span>{{ currentFile }}</span>
        <span>
          {{ progress.phase === 'hashing' ? '计算校验值…' : progress.phase === 'init' ? '建立会话…' : progress.phase === 'merging' ? '合并校验…' : `${progress.percent}% · ${formatSpeed(progress.speedBps)} · ${progress.concurrency} 连接 · ${(progress.chunkSize / 1024 / 1024).toFixed(1)} MiB/片` }}
        </span>
      </div>
      <div class="ml-transfer-bar"><i :style="{ width: `${progress.percent}%` }"></i></div>
    </div>

    <div v-if="loading" class="state-box">加载中…</div>
    <template v-else>
      <div class="ml-section-head">
        <strong>图片（{{ images.length }}）</strong>
        <select v-model.number="pageSize" class="vb-cat-select">
          <option :value="24">每页 24 个</option>
          <option :value="48">每页 48 个</option>
          <option :value="96">每页 96 个</option>
        </select>
      </div>
      <div v-if="shownImages.length" class="ml-grid">
        <div v-for="item in shownImages" :key="item.name" class="ml-card" :class="{ 'ml-selected': selected.has(item.name) }">
          <label v-if="unusedOnly" class="ml-check" @click.stop>
            <input type="checkbox" :checked="selected.has(item.name)" @change="toggleSelect(item.name)" />
            <span>选中</span>
          </label>
          <div class="ml-thumb" @click="previewUrl = item.url">
            <img :src="item.url" :alt="item.name" loading="lazy" />
          </div>
          <div class="ml-meta">
            <div class="ml-name" :title="item.name">{{ item.name }}</div>
            <div class="ml-sub">{{ formatSize(item.size) }} · {{ item.modified || item.storage }}</div>
          </div>
          <div class="ml-actions">
            <button type="button" class="btn btn-ghost btn-sm" @click="copyText(item.url, '地址')">
              {{ copiedName === '地址' ? '已复制' : '复制地址' }}
            </button>
            <button type="button" class="btn btn-ghost btn-sm" @click="copyText(`![${item.name}](${item.url})`, 'Markdown 引用')">引用</button>
            <button type="button" class="btn btn-ghost btn-sm" @click="emit('pick', item.url)">选用</button>
            <a class="btn btn-ghost btn-sm" :href="downloadUrl(item)" download>下载</a>
            <button type="button" class="btn btn-danger btn-sm" @click="remove(item)">删除</button>
          </div>
        </div>
      </div>
      <div v-else class="ml-empty">
        <div class="ml-empty-icon">🖼</div>
        <p>{{ keyword || unusedOnly ? '没有匹配的图片' : '还没有上传图片，点击「上传文件」或直接拖进来' }}</p>
      </div>

      <div class="ml-section-head ml-attach-head" @click="attachmentsOpen = !attachmentsOpen">
        <strong>{{ attachmentsOpen ? '▾' : '▸' }} 视频和附件 · MP4 / PDF / ZIP / DOCX / XLSX（{{ attachments.length }}）</strong>
      </div>
      <div v-if="attachmentsOpen" class="ml-attach-list">
        <div v-if="shownAttachments.length" class="ml-attach-grid">
          <div v-for="item in shownAttachments" :key="item.name" class="ml-attach-card" :class="{ 'ml-selected': selected.has(item.name) }">
            <label v-if="unusedOnly" class="ml-check ml-check-inline" @click.stop>
              <input type="checkbox" :checked="selected.has(item.name)" @change="toggleSelect(item.name)" />
              <span>选中</span>
            </label>
            <div class="ml-file-icon">{{ extLabel(item.name) }}</div>
            <div class="ml-meta">
              <div class="ml-name" :title="item.name">{{ item.name }}</div>
              <div class="ml-sub">{{ formatSize(item.size) }} · {{ item.modified || item.storage }}</div>
            </div>
            <div class="ml-actions">
              <button type="button" class="btn btn-ghost btn-sm" @click="copyText(item.url, '地址')">复制地址</button>
              <button type="button" class="btn btn-ghost btn-sm" @click="copyText(`[${item.name}](${item.url})`, 'Markdown 引用')">引用</button>
              <button type="button" class="btn btn-ghost btn-sm" @click="emit('pick', item.url)">选用</button>
              <button type="button" class="btn btn-danger btn-sm" @click="remove(item)">删除</button>
            </div>
          </div>
        </div>
        <div v-else class="ml-empty"><p>暂无视频或附件</p></div>
      </div>
    </template>

    <Teleport to="body">
      <div v-if="previewUrl" class="ml-lightbox" @click.self="previewUrl = ''">
        <button type="button" class="ml-lightbox-close" @click="previewUrl = ''">×</button>
        <img :src="previewUrl" alt="图片预览" />
      </div>
    </Teleport>
  </div>
</template>
