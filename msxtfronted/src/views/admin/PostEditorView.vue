<script setup vapor lang="ts">
import { computed, onMounted, reactive, ref } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { api, type ArticleTemplate, type PostPayload } from '@/api'
import { categories, loadSite, notify, user } from '@/composables/useSite'
import ImageUpload from '@/components/ImageUpload.vue'
import MarkdownEditor from '@/components/MarkdownEditor.vue'
import { icon } from '@/utils/editorIcons'
import { uploadFileSmart } from '@/utils/transfer'
import { ADMIN_ENTRY } from '@/config'

const route = useRoute()
const router = useRouter()
const editingId = computed(() => route.params.id ? Number(route.params.id) : 0)
const loading = ref(false)
const saving = ref(false)
const saveStatus = ref('未保存')
const metaOpen = ref(false)
const templateList = ref<ArticleTemplate[]>([])

const form = reactive({
  title: '',
  slug: '',
  summary: '',
  content: '',
  cover_url: '',
  category_id: null as number | null,
  tagsText: '',
  status: 'draft',
  pinned: false,
  featured: false,
})

onMounted(async () => {
  if (!user.value) {
    router.replace(`${ADMIN_ENTRY}/login`)
    return
  }
  await loadSite()
  if (!editingId.value) api.templates().then((t) => { templateList.value = t }).catch(() => {})
  if (editingId.value) {
    loading.value = true
    try {
      // 管理端接口：草稿也能读取全文，且不会给文章增加阅读量（1 次请求替代列表+公开详情）
      const full = await api.adminPost(editingId.value)
      form.title = full.title
      form.slug = full.slug
      form.summary = full.summary
      form.content = full.content
      form.cover_url = full.cover_url
      form.category_id = full.category_id
      form.tagsText = full.tags.join(', ')
      form.status = full.status
      form.pinned = full.pinned
      form.featured = full.featured
      saveStatus.value = '已加载'
    } catch (e) {
      notify(e instanceof Error ? e.message : '加载文章失败', 'error')
    } finally {
      loading.value = false
    }
  }
})

function applyTemplate(id: number) {
  const tpl = templateList.value.find((t) => t.id === id)
  if (!tpl) return
  if (form.content.trim() && !confirm(`套用模板「${tpl.name}」会覆盖当前正文，确定继续吗？`)) return
  form.content = tpl.content || ''
  notify(`已套用模板「${tpl.name}」`, 'success')
}

async function uploadImage(file: File): Promise<string> {
  const res = await uploadFileSmart(file, { priority: 'high' })
  notify(res.instant ? '秒传命中' : '文件上传成功', 'success')
  return res.url
}

async function save(statusOverride?: string) {
  if (!form.title.trim()) {
    notify('请填写文章标题', 'error')
    return
  }
  if (!form.content.trim()) {
    notify('请填写文章内容', 'error')
    return
  }
  saving.value = true
  saveStatus.value = '保存中…'
  try {
    const payload: PostPayload = {
      title: form.title.trim(),
      slug: form.slug.trim() || undefined,
      summary: form.summary.trim() || undefined,
      content: form.content,
      cover_url: form.cover_url.trim(),
      category_id: form.category_id,
      tags: form.tagsText
        .split(/[,，]/)
        .map((t) => t.trim())
        .filter(Boolean),
      status: statusOverride || form.status,
      pinned: form.pinned,
      featured: form.featured,
    }
    if (editingId.value) await api.updatePost(editingId.value, payload)
    else await api.createPost(payload)
    await loadSite(true)
    saveStatus.value = '已保存'
    notify(statusOverride === 'published' ? '文章已发布 ✦' : '草稿已保存', 'success')
    router.push(ADMIN_ENTRY)
  } catch (e) {
    saveStatus.value = '保存失败'
    notify(e instanceof Error ? e.message : '保存失败', 'error')
  } finally {
    saving.value = false
  }
}
</script>

<template>
  <div class="admin-shell vb-editor-page">
    <header class="vb-editor-header">
      <RouterLink :to="ADMIN_ENTRY" class="vb-icon-link" title="返回管理后台">
        <span v-html="icon('undo')" />
      </RouterLink>
      <input v-model="form.title" class="vb-title-input" placeholder="文章标题" />
      <div class="vb-editor-actions">
        <select
          v-if="templateList.length"
          class="vb-tpl-picker"
          value=""
          title="套用文章模板"
          @change="applyTemplate(Number(($event.target as HTMLSelectElement).value))"
        >
          <option value="">套用模板…</option>
          <option v-for="t in templateList" :key="t.id" :value="t.id">{{ t.name }}</option>
        </select>
        <button type="button" class="btn btn-ghost btn-sm" @click="metaOpen = true">
          <span v-html="icon('note')" /> 文章设置
        </button>
        <button type="button" class="btn btn-ghost btn-sm" :disabled="saving" @click="save('draft')">保存草稿</button>
        <button type="button" class="btn btn-primary btn-sm" :disabled="saving" @click="save('published')">
          {{ saving ? '发布中…' : '发布文章' }}
        </button>
      </div>
    </header>

    <div v-if="loading" class="state-box">加载文章中…</div>
    <MarkdownEditor
      v-else
      v-model="form.content"
      :status="saveStatus"
      :upload="uploadImage"
      @save="save('draft')"
    />

    <div v-if="metaOpen" class="vb-modal-backdrop" @click.self="metaOpen = false">
      <div class="vb-modal-panel">
        <div class="vb-modal-head">
          <h2>文章设置</h2>
          <button type="button" class="vb-icon-link" @click="metaOpen = false"><span v-html="icon('close')" /></button>
        </div>
        <div class="vb-modal-body">
          <div class="editor-grid">
            <label class="field"><span>自定义 URL 别名（可选）</span><input v-model="form.slug" placeholder="留空则根据标题自动生成" /></label>
            <label class="field"><span>分类</span>
              <select v-model="form.category_id">
                <option :value="null">未分类</option>
                <option v-for="c in categories" :key="c.id" :value="c.id">{{ c.name }}</option>
              </select>
            </label>
          </div>
          <label class="field"><span>标签（逗号分隔）</span><input v-model="form.tagsText" placeholder="Rust, Vue, 随笔" /></label>
          <ImageUpload v-model="form.cover_url" title="文章封面图（可选）" />
          <label class="field"><span>摘要（可选）</span><textarea v-model="form.summary" rows="3" placeholder="留空则自动从正文提取"></textarea></label>
          <div class="checkbox-row">
            <label><input v-model="form.pinned" type="checkbox" /> 置顶文章（始终排在列表最前）</label>
            <span class="muted" style="font-size: 12px">当前状态：{{ form.status === 'published' ? '已发布' : '草稿' }}</span>
          </div>
          <div class="checkbox-row">
            <label><input v-model="form.featured" type="checkbox" /> 设为精选文章（高亮并优先于普通文章）</label>
          </div>
        </div>
        <div class="vb-modal-foot">
          <button type="button" class="btn btn-primary btn-sm" @click="metaOpen = false">完成</button>
        </div>
      </div>
    </div>
  </div>
</template>
