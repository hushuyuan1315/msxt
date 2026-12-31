<script setup vapor lang="ts">
import { computed, onMounted, reactive, ref } from 'vue'
import { useRouter } from 'vue-router'
import {
  api,
  setToken,
  type ArticleTemplate,
  type Category,
  type Comment,
  type Contact,
  type QuotaStatus,
  type PostSummary,
  type Project,
  type SettingsPayload,
  type SiteSettings,
  type StorageConfig,
  type StoragePayload,
} from '@/api'
import { ADMIN_ENTRY } from '@/config'
import { clearSession, loadSite, notify, settings, stats, user } from '@/composables/useSite'
import { formatDate, formatNumber } from '@/utils/format'
import { uploadFileSmart } from '@/utils/transfer'
import ImageUpload from '@/components/ImageUpload.vue'
import PasswordInput from '@/components/PasswordInput.vue'
import MediaLibrary from './MediaLibrary.vue'

const router = useRouter()
type Tab = 'overview' | 'posts' | 'categories' | 'templates' | 'projects' | 'contacts' | 'comments' | 'media' | 'hero' | 'storage' | 'settings'
const tab = ref<Tab>('overview')
const loading = ref(false)
const mediaPickTarget = ref<'hero_badge_image' | 'project_icon' | 'author_avatar' | 'author_banner' | ''>('')
const mediaReturnTab = ref<Tab>('hero')

function openMediaPicker(target: 'hero_badge_image' | 'project_icon' | 'author_avatar' | 'author_banner') {
  mediaPickTarget.value = target
  mediaReturnTab.value = tab.value
  tab.value = 'media'
}

function onMediaPick(url: string) {
  if (mediaPickTarget.value === 'hero_badge_image') heroForm.hero_badge_image = url
  else if (mediaPickTarget.value === 'project_icon') projectForm.icon_url = url
  else if (mediaPickTarget.value === 'author_avatar') settingsForm.author_avatar = url
  else if (mediaPickTarget.value === 'author_banner') settingsForm.author_banner = url
  const back = mediaReturnTab.value
  mediaPickTarget.value = ''
  tab.value = back
  notify('已选用图片，点击保存后生效', 'success')
}

const postList = ref<PostSummary[]>([])
const catList = ref<Category[]>([])
const commentList = ref<Comment[]>([])
const projectList = ref<Project[]>([])
const contactList = ref<Contact[]>([])

// 公开站点 KV 快照发布状态（管理员改完内容后手动点「发布公开快照」同步给匿名访客）
const snapshotInfo = ref<{ mode: string; published_at: string | null; post_count: number } | null>(null)
const publishingSnapshot = ref(false)
async function loadSnapshotStatus() {
  try {
    snapshotInfo.value = await api.snapshotStatus()
  } catch {
    snapshotInfo.value = null
  }
}
async function publishSnapshot() {
  publishingSnapshot.value = true
  try {
    const res = await api.publishSnapshot()
    notify(
      res.message || `公开快照已发布 · ${res.generated_at ? formatDate(res.generated_at) : ''} · 访客可见最新内容`,
      'success',
    )
    await loadSnapshotStatus()
  } catch (e) {
    notify(e instanceof Error ? e.message : '发布公开快照失败', 'error')
  } finally {
    publishingSnapshot.value = false
  }
}

// R2 应用预算实时用量（仅 Worker 提供）
const quota = ref<QuotaStatus | null>(null)
async function loadQuota() {
  try {
    quota.value = await api.quota()
  } catch {
    quota.value = null
  }
}
function quotaBarColor(pct: number) {
  return pct >= 90 ? '#ef4444' : pct >= 80 ? '#f59e0b' : '#3465ef'
}

// VanBlog Dashboard 风格的 UV/PV 趋势
const trend = ref<{ date: string; uv: number; pv: number }[]>([])
const trendDays = ref(14)
async function loadTrend(days = trendDays.value) {
  try {
    const res = await api.visitsTrend(days)
    trend.value = res.grid
  } catch {
    trend.value = []
  }
}

function chartGeometry(key: 'uv' | 'pv') {
  const items = trend.value
  const w = 720
  const h = 170
  const max = Math.max(1, ...items.map((i) => i[key]))
  const step = items.length > 1 ? w / (items.length - 1) : w
  const pts = items.map((i, idx) => [idx * step, h - (i[key] / max) * (h - 16) - 8] as const)
  const line = pts.map((p, idx) => `${idx === 0 ? 'M' : 'L'}${p[0].toFixed(1)},${p[1].toFixed(1)}`).join(' ')
  const area = pts.length ? `${line} L${w},${h} L0,${h} Z` : ''
  return { line, area }
}

// VanBlog 列表筛选与分页
const postQuery = ref('')
const postStatus = ref<'all' | 'published' | 'draft'>('all')
const postPage = ref(1)
const commentQuery = ref('')
const commentStatus = ref<'all' | 'pending' | 'approved' | 'spam'>('all')
const commentPage = ref(1)
const pageSize = 10

const filteredPosts = computed(() =>
  postList.value.filter((p) => {
    if (postStatus.value !== 'all' && p.status !== postStatus.value) return false
    const q = postQuery.value.trim().toLowerCase()
    return !q || p.title.toLowerCase().includes(q) || p.slug.toLowerCase().includes(q)
  }),
)
const pagedPosts = computed(() => filteredPosts.value.slice((postPage.value - 1) * pageSize, postPage.value * pageSize))
const filteredComments = computed(() =>
  commentList.value.filter((c) => {
    if (commentStatus.value !== 'all' && c.status !== commentStatus.value) return false
    const q = commentQuery.value.trim().toLowerCase()
    return !q || c.author.toLowerCase().includes(q) || c.content.toLowerCase().includes(q)
  }),
)
const pagedComments = computed(() =>
  filteredComments.value.slice((commentPage.value - 1) * pageSize, commentPage.value * pageSize),
)

const settingsSections = [
  { id: 'basic', label: '基础设置' },
  { id: 'author', label: '博主信息' },
  { id: 'footer', label: '页脚与备案' },
  { id: 'comment', label: '评论设置' },
  { id: 'password', label: '账号安全' },
]
const settingsActive = ref('basic')
function gotoSettingsSection(id: string) {
  settingsActive.value = id
  document.getElementById(`settings-${id}`)?.scrollIntoView({ behavior: 'smooth', block: 'start' })
}
const settingsForm = reactive<SiteSettings>({ ...settings.value })
const heroForm = reactive({
  site_title: '',
  author_name: '',
  author_bio: '',
  hero_greeting: '',
  hero_name: '',
  hero_wave: '',
  hero_title: '',
  hero_subtitle: '',
  hero_tagline: '',
  hero_badge_line1: '',
  hero_badge_line2: '',
  hero_badge_en: '',
  hero_badge_image: '',
  github_url: '',
  contact_url: '',
  blog_url: '',
  source_url: '',
  email: '',
})

const newCatName = ref('')
const newCatParent = ref(0)

const templateList = ref<ArticleTemplate[]>([])
const tplForm = reactive({
  id: 0,
  name: '',
  description: '',
  content: '',
})
const tplDialogOpen = ref(false)
const projectForm = reactive({
  id: 0,
  icon_url: '',
  icon_text: '',
  title: '',
  description: '',
  link_text: '查看详情',
  link: '',
  sort_order: 0,
})
const contactForm = reactive<{ id: number; label: string; value: string; type: 'text' | 'link' | 'image' }>({
  id: 0,
  label: '',
  value: '',
  type: 'text',
})
const storageForm = reactive<StorageConfig>({
  storage_type: 'local',
  r2_endpoint: '',
  r2_region: 'auto',
  r2_bucket: '',
  r2_access_key_id: '',
  r2_secret_key_set: false,
  r2_public_base_url: '',
})
const r2SecretInput = ref('')
const savingStorage = ref(false)
const testingStorage = ref(false)
const savingSettings = ref(false)
const savingHero = ref(false)
const pwdForm = reactive({ old_password: '', new_password: '' })

function syncHeroForm() {
  Object.assign(heroForm, {
    site_title: settings.value.site_title,
    author_name: settings.value.author_name,
    author_bio: settings.value.author_bio,
    hero_greeting: settings.value.hero_greeting,
    hero_name: settings.value.hero_name,
    hero_wave: settings.value.hero_wave,
    hero_title: settings.value.hero_title,
    hero_subtitle: settings.value.hero_subtitle,
    hero_tagline: settings.value.hero_tagline,
    hero_badge_line1: settings.value.hero_badge_line1,
    hero_badge_line2: settings.value.hero_badge_line2,
    hero_badge_en: settings.value.hero_badge_en,
    hero_badge_image: settings.value.hero_badge_image,
    github_url: settings.value.github_url,
    contact_url: settings.value.contact_url,
    blog_url: settings.value.blog_url,
    source_url: settings.value.source_url,
    email: settings.value.email,
  })
}

async function loadAll() {
  loading.value = true
  try {
    const [p, c, cm, pr, ct, s, st, tr] = await Promise.all([
      api.adminPosts(), api.categories(true), api.adminComments(), api.projects(), api.contacts(), api.settings(), api.storage(), api.visitsTrend(trendDays.value),
    ])
    postList.value = p
    catList.value = c
    commentList.value = cm
    projectList.value = pr
    contactList.value = ct
    trend.value = tr.grid
    Object.assign(settingsForm, s)
    Object.assign(storageForm, st)
    r2SecretInput.value = ''
    syncHeroForm()
    await loadSite(true)
    await loadQuota()
    await loadSnapshotStatus()
  } catch (e) {
    notify(e instanceof Error ? e.message : '加载数据失败', 'error')
  } finally {
    loading.value = false
  }
}

onMounted(() => {
  if (!user.value) {
    router.replace(`${ADMIN_ENTRY}/login`)
    return
  }
  loadAll()
})

function switchTab(next: Tab) {
  tab.value = next
  if (next === 'overview') { loadTrend(trendDays.value); loadQuota() }
  if (next === 'settings') Object.assign(settingsForm, settings.value)
  if (next === 'hero') syncHeroForm()
  if (next === 'templates') loadTemplates()
  if (next === 'storage') {
    api.storage().then((st) => Object.assign(storageForm, st)).catch(() => {})
  }
}

function storagePayload(): StoragePayload {
  return {
    storage_type: storageForm.storage_type,
    r2_endpoint: storageForm.r2_endpoint,
    r2_region: storageForm.r2_region,
    r2_bucket: storageForm.r2_bucket,
    r2_access_key_id: storageForm.r2_access_key_id,
    r2_secret_access_key: r2SecretInput.value.trim(),
    r2_public_base_url: storageForm.r2_public_base_url,
  }
}

async function saveStorage() {
  savingStorage.value = true
  try {
    const updated = await api.updateStorage(storagePayload())
    Object.assign(storageForm, updated)
    r2SecretInput.value = ''
    notify(updated.storage_type === 'r2' ? '已切换至 Cloudflare R2 图床并验证通过' : '已切换至本地图床', 'success')
  } catch (e) {
    notify(e instanceof Error ? e.message : '保存图床设置失败', 'error')
  } finally {
    savingStorage.value = false
  }
}

async function testStorage() {
  testingStorage.value = true
  try {
    await api.testStorage(storagePayload())
    notify('R2 连接成功，测试文件已上传并清理', 'success')
  } catch (e) {
    notify(e instanceof Error ? e.message : '连接测试失败', 'error')
  } finally {
    testingStorage.value = false
  }
}

function logout() {
  clearSession()
  router.push(`${ADMIN_ENTRY}/login`)
}

async function togglePostStatus(post: PostSummary) {
  const next = post.status === 'published' ? 'draft' : 'published'
  try {
    const updated = await api.updatePostStatus(post.id, next)
    Object.assign(post, updated)
    await loadSite(true)
    notify(next === 'published' ? '文章已发布' : '已转为草稿', 'success')
  } catch (e) {
    notify(e instanceof Error ? e.message : '操作失败', 'error')
  }
}

async function removePost(post: PostSummary) {
  if (!confirm(`确定删除《${post.title}》吗？相关评论也会一并删除。`)) return
  try {
    await api.deletePost(post.id)
    postList.value = postList.value.filter((p) => p.id !== post.id)
    await loadSite(true)
    notify('文章已删除', 'success')
  } catch (e) {
    notify(e instanceof Error ? e.message : '删除失败', 'error')
  }
}

async function reloadCategories() {
  catList.value = await api.categories(true)
  await loadSite(true)
}

async function addCategory() {
  const name = newCatName.value.trim()
  if (!name) return
  try {
    await api.createCategory({ name, parent_id: newCatParent.value || null })
    newCatName.value = ''
    await reloadCategories()
    notify('分类已创建', 'success')
  } catch (e) {
    notify(e instanceof Error ? e.message : '创建分类失败', 'error')
  }
}

async function patchCategory(cat: Category, payload: Partial<{ name: string; parent_id: number | null; hidden: boolean }>, okMsg = '分类已更新') {
  try {
    await api.updateCategory(cat.id, payload)
    await reloadCategories()
    notify(okMsg, 'success')
  } catch (e) {
    notify(e instanceof Error ? e.message : '更新分类失败', 'error')
  }
}

function renameCategory(cat: Category) {
  const next = prompt('输入新的分类名称：', cat.name)?.trim()
  if (!next || next === cat.name) return
  void patchCategory(cat, { name: next }, '分类已重命名')
}

async function reorderCategories(next: Category[], msg: string) {
  const prev = catList.value
  catList.value = next
  try {
    await api.reorderCategories(next.map((c) => c.id))
    await loadSite(true)
    notify(msg, 'success')
  } catch (e) {
    catList.value = prev
    notify(e instanceof Error ? e.message : '排序失败', 'error')
  }
}

function moveCategory(index: number, dir: -1 | 1) {
  const target = index + dir
  if (target < 0 || target >= catList.value.length) return
  const next = [...catList.value]
  ;[next[index], next[target]] = [next[target], next[index]]
  void reorderCategories(next, '分类排序已更新')
}

function sortCategories(mode: 'name' | 'newest') {
  const next = [...catList.value].sort((a, b) =>
    mode === 'name' ? a.name.localeCompare(b.name, 'zh-CN', { numeric: true }) : b.id - a.id,
  )
  void reorderCategories(next, '分类排序已更新')
}

async function removeCategory(cat: Category) {
  if (!confirm(`确定删除分类「${cat.name}」吗？该分类下的文章会保留但不再归类。`)) return
  try {
    await api.deleteCategory(cat.id)
    await reloadCategories()
    notify('分类已删除', 'success')
  } catch (e) {
    notify(e instanceof Error ? e.message : '删除失败', 'error')
  }
}

async function resetDemoData() {
  if (!confirm('确定清除初始化写入的示例文章、示例评论、示例项目/联系方式，并将阅读/点赞计数归零吗？你自己写的内容不会受影响。')) return
  try {
    const res = await api.resetDemo()
    await loadAll()
    notify(`已清除示例数据（文章 ${res.deleted_posts} 篇、评论 ${res.deleted_comments} 条）`, 'success')
  } catch (e) {
    notify(e instanceof Error ? e.message : '清理失败', 'error')
  }
}

// ============ 文章模板 ============
async function loadTemplates() {
  try {
    templateList.value = await api.templates()
  } catch (e) {
    notify(e instanceof Error ? e.message : '加载模板失败', 'error')
  }
}

function resetTemplateForm() {
  Object.assign(tplForm, { id: 0, name: '', description: '', content: '' })
}

function openTemplate(tpl?: ArticleTemplate) {
  if (tpl) {
    Object.assign(tplForm, {
      id: tpl.id,
      name: tpl.name,
      description: tpl.description,
      content: tpl.content,
    })
  } else resetTemplateForm()
  tplDialogOpen.value = true
}

async function saveTemplate() {
  if (!tplForm.name.trim()) {
    notify('请输入模板名称', 'error')
    return
  }
  try {
    const payload = {
      name: tplForm.name.trim(),
      description: tplForm.description.trim(),
      content: tplForm.content,
    }
    if (tplForm.id) await api.updateTemplate(tplForm.id, payload)
    else await api.createTemplate(payload)
    tplDialogOpen.value = false
    resetTemplateForm()
    await loadTemplates()
    notify('模板已保存', 'success')
  } catch (e) {
    notify(e instanceof Error ? e.message : '保存模板失败', 'error')
  }
}

async function removeTemplate(tpl: ArticleTemplate) {
  if (!confirm(`确定删除模板「${tpl.name}」吗？`)) return
  try {
    await api.deleteTemplate(tpl.id)
    templateList.value = templateList.value.filter((t) => t.id !== tpl.id)
    notify('模板已删除', 'success')
  } catch (e) {
    notify(e instanceof Error ? e.message : '删除失败', 'error')
  }
}

async function createDraftFromTemplate(tpl: ArticleTemplate) {
  try {
    const created = await api.createPost({
      title: `${tpl.name} - 草稿`,
      content: tpl.content || '',
      status: 'draft',
    })
    await router.push(`${ADMIN_ENTRY}/posts/${created.id}/edit`)
    notify('已根据模板创建草稿', 'success')
  } catch (e) {
    notify(e instanceof Error ? e.message : '创建草稿失败', 'error')
  }
}

async function setCommentStatus(comment: Comment, status: string) {
  try {
    const updated = await api.updateCommentStatus(comment.id, status)
    Object.assign(comment, updated)
    await loadSite(true)
    notify('评论状态已更新', 'success')
  } catch (e) {
    notify(e instanceof Error ? e.message : '操作失败', 'error')
  }
}

async function removeComment(comment: Comment) {
  if (!confirm('确定删除这条评论吗？')) return
  try {
    await api.deleteComment(comment.id)
    commentList.value = commentList.value.filter((c) => c.id !== comment.id)
    await loadSite(true)
    notify('评论已删除', 'success')
  } catch (e) {
    notify(e instanceof Error ? e.message : '删除失败', 'error')
  }
}

async function saveSettings() {
  savingSettings.value = true
  try {
    const payload: SettingsPayload = { ...settingsForm }
    const updated = await api.updateSettings(payload)
    Object.assign(settingsForm, updated)
    settings.value = updated
    await loadSite(true)
    notify('站点设置已保存', 'success')
  } catch (e) {
    notify(e instanceof Error ? e.message : '保存失败', 'error')
  } finally {
    savingSettings.value = false
  }
}

async function saveHero() {
  savingHero.value = true
  try {
    const updated = await api.updateSettings({ ...heroForm })
    Object.assign(settingsForm, updated)
    settings.value = updated
    syncHeroForm()
    await loadSite(true)
    notify('首页文案已保存', 'success')
  } catch (e) {
    notify(e instanceof Error ? e.message : '保存失败', 'error')
  } finally {
    savingHero.value = false
  }
}

function resetProjectForm() {
  projectForm.id = 0
  projectForm.icon_url = ''
  projectForm.icon_text = ''
  projectForm.title = ''
  projectForm.description = ''
  projectForm.link_text = '查看详情'
  projectForm.link = ''
  projectForm.sort_order = 0
}

function editProject(p: Project) {
  Object.assign(projectForm, {
    id: p.id,
    icon_url: p.icon_url,
    icon_text: p.icon_text,
    title: p.title,
    description: p.description,
    link_text: p.link_text,
    link: p.link,
    sort_order: p.sort_order,
  })
}

async function saveProject() {
  if (!projectForm.title.trim()) {
    notify('请输入项目名称', 'error')
    return
  }
  const payload = {
    icon_url: projectForm.icon_url,
    icon_text: projectForm.icon_text,
    title: projectForm.title,
    description: projectForm.description,
    link_text: projectForm.link_text,
    link: projectForm.link,
    sort_order: Number(projectForm.sort_order) || 0,
  }
  try {
    if (projectForm.id) await api.updateProject(projectForm.id, payload)
    else await api.createProject(payload)
    resetProjectForm()
    projectList.value = await api.projects()
    notify('项目已保存', 'success')
  } catch (e) {
    notify(e instanceof Error ? e.message : '保存失败', 'error')
  }
}

async function removeProject(p: Project) {
  if (!confirm(`确定删除项目「${p.title}」吗？`)) return
  try {
    await api.deleteProject(p.id)
    projectList.value = projectList.value.filter((item) => item.id !== p.id)
    notify('项目已删除', 'success')
  } catch (e) {
    notify(e instanceof Error ? e.message : '删除失败', 'error')
  }
}

function resetContactForm() {
  Object.assign(contactForm, { id: 0, label: '', value: '', type: 'text' })
}

function editContact(c: Contact) {
  Object.assign(contactForm, {
    id: c.id,
    label: c.label,
    value: c.value,
    type: c.type || 'text',
  })
}

function absoluteMediaUrl(value: string): string {
  const v = value.trim()
  if (v.startsWith('/') && !v.startsWith('//')) return new URL(v, window.location.origin).href
  return v
}

async function uploadContactImage(event: Event) {
  const input = event.target as HTMLInputElement
  const file = input.files?.[0]
  if (!file) return
  try {
    const res = await uploadFileSmart(file, { priority: 'normal' })
    contactForm.value = absoluteMediaUrl(res.url)
    notify(res.instant ? '秒传命中' : '图片已上传', 'success')
  } catch (e) {
    notify(e instanceof Error ? e.message : '上传失败', 'error')
  } finally {
    input.value = ''
  }
}

async function saveContact() {
  if (!contactForm.label.trim() || !contactForm.value.trim()) {
    notify('请填写名称与内容', 'error')
    return
  }
  const payload = {
    label: contactForm.label.trim(),
    value: contactForm.type === 'image' ? absoluteMediaUrl(contactForm.value) : contactForm.value.trim(),
    type: contactForm.type,
  }
  try {
    if (contactForm.id) await api.updateContact(contactForm.id, payload)
    else await api.createContact(payload)
    resetContactForm()
    contactList.value = await api.contacts()
    notify('联系方式已保存', 'success')
  } catch (e) {
    notify(e instanceof Error ? e.message : '保存失败', 'error')
  }
}

async function removeContact(c: Contact) {
  if (!confirm(`确定删除「${c.label}」吗？`)) return
  try {
    await api.deleteContact(c.id)
    contactList.value = contactList.value.filter((item) => item.id !== c.id)
    notify('联系方式已删除', 'success')
  } catch (e) {
    notify(e instanceof Error ? e.message : '删除失败', 'error')
  }
}

async function clearVisits() {
  if (!confirm('确定清空真实访客与访问次数统计吗？此操作不可恢复。')) return
  try {
    await api.clearVisits()
    await loadSite(true)
    notify('访问统计已清空', 'success')
  } catch (e) {
    notify(e instanceof Error ? e.message : '操作失败', 'error')
  }
}

async function changePassword() {
  if (!pwdForm.old_password || pwdForm.new_password.length < 6) {
    notify('请填写原密码，且新密码不少于 6 位', 'error')
    return
  }
  try {
    const res = await api.changePassword(pwdForm.new_password, pwdForm.old_password)
    setToken(res.token)
    user.value = res.user
    pwdForm.old_password = ''
    pwdForm.new_password = ''
    notify('登录密码已修改', 'success')
  } catch (e) {
    notify(e instanceof Error ? e.message : '修改失败', 'error')
  }
}
</script>

<template>
  <div class="admin-shell">
    <aside class="admin-side">
      <div class="admin-brand">
        <span class="brand-mark">✦</span>
        <span>{{ settings.site_title }}<small>VAPOR BLOG ADMIN</small></span>
      </div>
      <nav class="admin-nav">
        <div class="admin-nav-group">工作台</div>
        <button type="button" :class="{ active: tab === 'overview' }" @click="switchTab('overview')">◈ 概览</button>
        <div class="admin-nav-group">内容管理</div>
        <button type="button" :class="{ active: tab === 'posts' }" @click="switchTab('posts')">▤ 文章管理</button>
        <button type="button" :class="{ active: tab === 'categories' }" @click="switchTab('categories')">▥ 分类管理</button>
        <button type="button" :class="{ active: tab === 'templates' }" @click="switchTab('templates')">▧ 文章模板</button>
        <button type="button" :class="{ active: tab === 'media' }" @click="switchTab('media')">▣ 文件管理</button>
        <button type="button" :class="{ active: tab === 'comments' }" @click="switchTab('comments')">☰ 评论审核</button>
        <div class="admin-nav-group">首页与站点</div>
        <button type="button" :class="{ active: tab === 'projects' }" @click="switchTab('projects')">◫ 项目快捷方式</button>
        <button type="button" :class="{ active: tab === 'contacts' }" @click="switchTab('contacts')">✉ 联系方式</button>
        <button type="button" :class="{ active: tab === 'hero' }" @click="switchTab('hero')">✧ 首页文案</button>
        <div class="admin-nav-group">系统设置</div>
        <button type="button" :class="{ active: tab === 'storage' }" @click="switchTab('storage')">☁ 图床设置</button>
        <button type="button" :class="{ active: tab === 'settings' }" @click="switchTab('settings')">⚙ 站点设置</button>
      </nav>
      <div class="admin-side-foot">
        <span class="muted">当前账号：{{ user?.display_name }}</span>
        <div style="display: flex; gap: 8px">
          <RouterLink to="/" class="btn btn-ghost btn-sm" style="flex: 1">简约首页</RouterLink>
          <RouterLink to="/blog" class="btn btn-ghost btn-sm" style="flex: 1">博客</RouterLink>
          <button type="button" class="btn btn-danger btn-sm" @click="logout">退出</button>
        </div>
      </div>
    </aside>

    <div class="admin-content">
      <div class="admin-topbar">
        <h1>
          {{ tab === 'overview' ? '站点概览' : tab === 'posts' ? '文章管理' : tab === 'categories' ? '分类管理' : tab === 'templates' ? '文章模板' : tab === 'media' ? '文件管理' : tab === 'projects' ? '项目快捷方式' : tab === 'contacts' ? '联系方式' : tab === 'comments' ? '评论审核' : tab === 'hero' ? '首页文案' : tab === 'storage' ? '图床设置' : '站点设置' }}
        </h1>
        <div style="display: flex; gap: 8px; align-items: center">
          <button
            type="button"
            class="btn btn-primary"
            :disabled="publishingSnapshot"
            title="改完所有内容后点一次：把数据库当前公开数据发布给所有访客（每次点击约 1 次 Worker 写入）"
            @click="publishSnapshot"
          >
            {{ publishingSnapshot ? '发布中…' : '↻ 发布公开快照' }}
          </button>
          <RouterLink v-if="tab === 'posts' || tab === 'overview'" :to="`${ADMIN_ENTRY}/posts/new`" class="btn btn-ghost">＋ 写新文章</RouterLink>
        </div>
      </div>

      <div v-if="loading" class="state-box">加载中…</div>
      <template v-else>
        <!-- 概览（对齐 VanBlog Dashboard.tsx） -->
        <template v-if="tab === 'overview'">
          <div class="vb-quick-grid">
            <RouterLink :to="`${ADMIN_ENTRY}/posts/new`" class="vb-quick-card">
              <span class="vb-quick-icon">✎</span><span><strong>写文章</strong><small>新建文章或草稿</small></span>
            </RouterLink>
            <button type="button" class="vb-quick-card" @click="switchTab('media')">
              <span class="vb-quick-icon">▣</span><span><strong>文件管理</strong><small>上传与管理图片</small></span>
            </button>
            <button type="button" class="vb-quick-card" @click="switchTab('comments')">
              <span class="vb-quick-icon">☰</span><span><strong>待审评论</strong><small>{{ commentList.filter((c) => c.status === 'pending').length }} 条等待审核</small></span>
            </button>
            <button type="button" class="vb-quick-card" @click="switchTab('settings')">
              <span class="vb-quick-icon">⚙</span><span><strong>站点设置</strong><small>标题、作者与页脚</small></span>
            </button>
            <button type="button" class="vb-quick-card" @click="resetDemoData">
              <span class="vb-quick-icon">⌫</span><span><strong>清空示例数据</strong><small>移除演示文章与虚假计数</small></span>
            </button>
          </div>

          <div class="admin-cards">
            <div class="admin-kpi"><span>已发布文章</span><strong>{{ stats.posts }}</strong></div>
            <div class="admin-kpi"><span>真实访客 (UV)</span><strong>{{ formatNumber(stats.visitors) }}</strong></div>
            <div class="admin-kpi"><span>访问次数 (PV)</span><strong>{{ formatNumber(stats.site_views) }}</strong></div>
            <div class="admin-kpi"><span>文章阅读</span><strong>{{ formatNumber(stats.views) }}</strong></div>
            <div class="admin-kpi"><span>收获喜欢</span><strong>{{ formatNumber(stats.likes) }}</strong></div>
            <div class="admin-kpi"><span>评论数</span><strong>{{ stats.comments }}</strong></div>
          </div>

          <div class="admin-panel" style="margin-bottom: 18px">
            <div class="vb-toolbar">
              <div>
                <h3 class="admin-panel-title">↻ 公开站点数据同步</h3>
                <p class="admin-panel-desc" style="margin: 0">
                  所有改动都先写入数据库。确定不再修改后，点「发布公开快照」即可让匿名访客立即看到最新文章、草稿状态、置顶、联系方式与站点设置。<br />
                  上次发布：{{ snapshotInfo?.published_at ? formatDate(snapshotInfo.published_at) : '尚未发布（访客当前看构建期静态快照）' }}
                  <span v-if="snapshotInfo?.mode === 'local'"> · 本地模式实时读 SQLite，无需发布</span>
                  <span v-else> · 访客每次访问约 1 次轻量 KV 读，不查数据库</span>
                </p>
              </div>
              <button type="button" class="btn btn-primary btn-sm" :disabled="publishingSnapshot" @click="publishSnapshot">
                {{ publishingSnapshot ? '发布中…' : '立即同步给访客' }}
              </button>
            </div>
          </div>

          <div v-if="quota" class="admin-panel" style="margin-bottom: 18px">
            <div class="vb-toolbar">
              <div>
                <h3 class="admin-panel-title">🛡️ R2 应用预算 · {{ quota.month }}</h3>
                <p class="admin-panel-desc" style="margin: 0">
                  80% 预警、90% 拒绝相关操作，账单以云端为准· {{ quota.mail_alerts ? '邮件告警已就绪' : '未绑定管理员邮箱，暂无邮件告警' }}
                </p>
              </div>
              <button type="button" class="btn btn-ghost btn-sm" @click="loadQuota">刷新用量</button>
            </div>
            <div v-if="!quota.protected" class="quota-alert">尚未核对 R2 存量，写入已暂停。请按部署文档初始化。</div>
            <div v-else-if="quota.audited === false" class="quota-alert">本月尚未对账，请按部署文档核对 R2 存量和操作次数。</div>
            <div v-if="Math.max(quota.storage.percent_of_free, quota.class_a.percent_of_free, quota.class_b.percent_of_free) >= 80" class="quota-alert">
              ⚠️ 已有免费额度达到 80%：请核对 Cloudflare 实际存储与操作次数。
            </div>
            <div class="quota-grid">
              <div v-for="m in [
                { label: 'R2 存储', used: quota.protected ? quota.storage.used_gb + ' GB' : '待核对', free: quota.storage.free_gb + ' GB', pct: quota.storage.percent_of_free },
                { label: 'A 类操作（写/列）', used: formatNumber(quota.class_a.used || 0), free: formatNumber(quota.class_a.free || 0), pct: quota.class_a.percent_of_free },
                { label: 'B 类操作（读）', used: formatNumber(quota.class_b.used || 0), free: formatNumber(quota.class_b.free || 0), pct: quota.class_b.percent_of_free },
              ]" :key="m.label" class="quota-row">
                <div class="quota-row-head"><span>{{ m.label }}</span><span>{{ m.used }} / {{ m.free }}（{{ m.pct }}%）</span></div>
                <div class="quota-track"><div class="quota-fill" :style="{ width: Math.min(100, m.pct) + '%', background: quotaBarColor(m.pct) }"></div></div>
              </div>
            </div>
          </div>

          <div class="admin-panel">
            <div class="vb-toolbar">
              <div>
                <h3 class="admin-panel-title">访问趋势</h3>
                <p class="admin-panel-desc" style="margin: 0">按天统计独立访客 (UV) 与访问次数 (PV)</p>
              </div>
              <div class="vb-toolbar-right">
                <select v-model.number="trendDays" class="vb-select" @change="loadTrend(trendDays)">
                  <option :value="7">近 7 天</option>
                  <option :value="14">近 14 天</option>
                  <option :value="30">近 30 天</option>
                </select>
                <button type="button" class="btn btn-ghost btn-sm" @click="clearVisits">清空统计</button>
              </div>
            </div>
            <svg class="vb-chart" viewBox="0 0 720 170" preserveAspectRatio="none" role="img" aria-label="访问趋势图">
              <defs>
                <linearGradient id="uvFill" x1="0" y1="0" x2="0" y2="1">
                  <stop offset="0%" stop-color="#3465ef" stop-opacity="0.22" />
                  <stop offset="100%" stop-color="#3465ef" stop-opacity="0" />
                </linearGradient>
                <linearGradient id="pvFill" x1="0" y1="0" x2="0" y2="1">
                  <stop offset="0%" stop-color="#22c55e" stop-opacity="0.14" />
                  <stop offset="100%" stop-color="#22c55e" stop-opacity="0" />
                </linearGradient>
              </defs>
              <line x1="0" y1="42" x2="720" y2="42" stroke="var(--vb-border)" stroke-dasharray="3 4" />
              <line x1="0" y1="86" x2="720" y2="86" stroke="var(--vb-border)" stroke-dasharray="3 4" />
              <line x1="0" y1="130" x2="720" y2="130" stroke="var(--vb-border)" stroke-dasharray="3 4" />
              <path :d="chartGeometry('pv').area" fill="url(#pvFill)" />
              <path :d="chartGeometry('pv').line" fill="none" stroke="#22c55e" stroke-width="1.8" />
              <path :d="chartGeometry('uv').area" fill="url(#uvFill)" />
              <path :d="chartGeometry('uv').line" fill="none" stroke="#3465ef" stroke-width="2.2" />
            </svg>
            <div class="vb-chart-legend">
              <span><i class="vb-chart-dot" style="background: #3465ef"></i>UV 独立访客</span>
              <span><i class="vb-chart-dot" style="background: #22c55e"></i>PV 访问次数</span>
              <span style="margin-left: auto">{{ trend[0]?.date || '' }} ~ {{ trend[trend.length - 1]?.date || '' }}</span>
            </div>
          </div>

          <div class="admin-form-grid" style="margin-top: 18px">
            <div class="admin-panel">
              <h3 class="admin-panel-title">最近文章</h3>
              <p class="admin-panel-desc">最近更新的文章内容</p>
              <table class="data-table">
                <thead><tr><th>标题</th><th>分类</th><th>状态</th><th>更新时间</th></tr></thead>
                <tbody>
                  <tr v-for="p in postList.slice(0, 6)" :key="p.id">
                    <td><RouterLink :to="`${ADMIN_ENTRY}/posts/${p.id}/edit`">{{ p.title }}</RouterLink></td>
                    <td class="muted">{{ p.category_name || '未分类' }}</td>
                    <td><span class="status-badge" :class="`status-${p.status}`">{{ p.status === 'published' ? '已发布' : '草稿' }}</span></td>
                    <td class="muted">{{ formatDate(p.updated_at, true) }}</td>
                  </tr>
                </tbody>
              </table>
            </div>
            <div class="admin-panel">
              <h3 class="admin-panel-title">待审评论</h3>
              <p class="admin-panel-desc">新评论需审核通过后才会公开展示</p>
              <table class="data-table">
                <thead><tr><th>评论者</th><th>内容</th><th>操作</th></tr></thead>
                <tbody>
                  <tr v-for="c in commentList.filter((i) => i.status === 'pending').slice(0, 6)" :key="c.id">
                    <td><strong>{{ c.author }}</strong></td>
                    <td class="muted">{{ c.content }}</td>
                    <td><button type="button" class="btn btn-ghost btn-sm" @click="setCommentStatus(c, 'approved')">通过</button></td>
                  </tr>
                  <tr v-if="!commentList.some((i) => i.status === 'pending')">
                    <td colspan="3" class="muted" style="text-align: center; padding: 30px">暂无待审评论</td>
                  </tr>
                </tbody>
              </table>
            </div>
          </div>
        </template>

        <!-- 文章管理（对齐 VanBlog Articles.tsx） -->
        <template v-else-if="tab === 'posts'">
          <div class="admin-panel">
            <div class="vb-toolbar">
              <div class="vb-toolbar-left">
                <input v-model="postQuery" class="vb-input" placeholder="搜索文章标题或链接…" @input="postPage = 1" />
                <select v-model="postStatus" class="vb-select" @change="postPage = 1">
                  <option value="all">全部状态</option>
                  <option value="published">已发布</option>
                  <option value="draft">草稿</option>
                </select>
              </div>
              <div class="vb-toolbar-right"><span class="muted" style="font-size: 12.5px">共 {{ filteredPosts.length }} 篇</span></div>
            </div>
            <table class="data-table">
              <thead><tr><th>标题</th><th>分类</th><th>状态</th><th>阅读</th><th>更新时间</th><th>操作</th></tr></thead>
              <tbody>
                <tr v-for="p in pagedPosts" :key="p.id">
                  <td>
                    <strong>{{ p.title }}</strong>
                    <span v-if="p.pinned" class="vb-featured" style="margin-left: 6px">置顶</span>
                    <span v-else-if="p.featured" class="vb-featured" style="margin-left: 6px">精选</span>
                    <div class="muted" style="font-size: 11.5px">/{{ p.slug }}</div>
                  </td>
                  <td class="muted">{{ p.category_name || '未分类' }}</td>
                  <td><span class="status-badge" :class="`status-${p.status}`">{{ p.status === 'published' ? '已发布' : '草稿' }}</span></td>
                  <td class="muted">{{ p.view_count }}</td>
                  <td class="muted">{{ formatDate(p.updated_at) }}</td>
                  <td>
                    <div class="row-actions">
                      <RouterLink :to="`${ADMIN_ENTRY}/posts/${p.id}/edit`" class="btn btn-ghost btn-sm">编辑</RouterLink>
                      <button type="button" class="btn btn-ghost btn-sm" @click="togglePostStatus(p)">
                        {{ p.status === 'published' ? '转草稿' : '发布' }}
                      </button>
                      <button type="button" class="btn btn-danger btn-sm" @click="removePost(p)">删除</button>
                    </div>
                  </td>
                </tr>
                <tr v-if="!pagedPosts.length"><td colspan="6" class="muted" style="text-align: center; padding: 30px">没有符合条件的文章</td></tr>
              </tbody>
            </table>
            <div v-if="filteredPosts.length > pageSize" class="vb-pager">
              <button type="button" class="btn btn-ghost btn-sm" :disabled="postPage <= 1" @click="postPage--">上一页</button>
              <span>{{ postPage }} / {{ Math.ceil(filteredPosts.length / pageSize) }}</span>
              <button type="button" class="btn btn-ghost btn-sm" :disabled="postPage * pageSize >= filteredPosts.length" @click="postPage++">下一页</button>
            </div>
          </div>
        </template>

        <!-- 分类管理（对齐 VanBlog DataManage：名称 + 上级分类 + 隐藏 + 排序，无描述） -->
        <template v-else-if="tab === 'categories'">
          <div class="admin-panel">
            <form class="vb-cat-add" @submit.prevent="addCategory">
              <input v-model="newCatName" placeholder="新增分类名称" />
              <select v-model.number="newCatParent" aria-label="上级分类">
                <option :value="0">顶级分类</option>
                <option v-for="c in catList" :key="c.id" :value="c.id">{{ c.name }}</option>
              </select>
              <button type="submit" class="btn btn-primary">＋ 添加</button>
            </form>
            <div class="vb-cat-sort">
              <button type="button" class="btn btn-ghost btn-sm" @click="sortCategories('name')">按名称排序</button>
              <button type="button" class="btn btn-ghost btn-sm" @click="sortCategories('newest')">最新创建优先</button>
              <span class="muted" style="font-size: 12px; margin-left: auto">共 {{ catList.length }} 个分类</span>
            </div>
          </div>
          <div class="admin-panel">
            <div v-if="!catList.length" class="state-box">暂无分类，在上方添加第一个分类</div>
            <table v-else class="data-table">
              <thead><tr><th>名称</th><th>上级分类</th><th>文章数</th><th>隐藏</th><th>操作</th></tr></thead>
              <tbody>
                <tr v-for="(c, idx) in catList" :key="c.id">
                  <td><strong>{{ c.name }}</strong><span v-if="c.hidden" class="vb-featured" style="margin-left: 6px">隐藏</span></td>
                  <td>
                    <select
                      class="vb-cat-select"
                      :value="c.parent_id || 0"
                      @change="patchCategory(c, { parent_id: Number(($event.target as HTMLSelectElement).value) || null })"
                    >
                      <option :value="0">顶级分类</option>
                      <option v-for="other in catList.filter((x) => x.id !== c.id)" :key="other.id" :value="other.id">{{ other.name }}</option>
                    </select>
                  </td>
                  <td>{{ c.post_count }}</td>
                  <td>
                    <label class="vb-switch">
                      <input type="checkbox" :checked="c.hidden" @change="patchCategory(c, { hidden: ($event.target as HTMLInputElement).checked }, c.hidden ? '已取消隐藏' : '已隐藏分类')" />
                      <span>隐藏</span>
                    </label>
                  </td>
                  <td>
                    <div class="row-actions">
                      <button type="button" class="btn btn-ghost btn-sm" title="重命名" @click="renameCategory(c)">✎</button>
                      <button type="button" class="btn btn-ghost btn-sm" title="上移" :disabled="idx === 0" @click="moveCategory(idx, -1)">↑</button>
                      <button type="button" class="btn btn-ghost btn-sm" title="下移" :disabled="idx === catList.length - 1" @click="moveCategory(idx, 1)">↓</button>
                      <button type="button" class="btn btn-danger btn-sm" @click="removeCategory(c)">删除</button>
                    </div>
                  </td>
                </tr>
              </tbody>
            </table>
          </div>
        </template>

        <!-- 文章模板（对齐 VanBlog Templates.tsx） -->
        <template v-else-if="tab === 'templates'">
          <div class="admin-panel">
            <div class="vb-tpl-head">
              <div>
                <h3 class="admin-panel-title" style="margin: 0">文章模板</h3>
                <p class="admin-panel-desc" style="margin: 4px 0 0">管理常用写作模板，一键生成新草稿</p>
              </div>
              <button type="button" class="btn btn-primary" @click="openTemplate()">＋ 新建模板</button>
            </div>
          </div>
          <div v-if="!templateList.length" class="admin-panel state-box">暂无模板，点击「新建模板」创建常用写作骨架</div>
          <div v-else class="vb-tpl-grid">
            <div v-for="tpl in templateList" :key="tpl.id" class="vb-tpl-card">
              <div>
                <div class="vb-tpl-name">{{ tpl.name }}</div>
                <div class="vb-tpl-desc">{{ tpl.description || '无描述' }}</div>
                <pre class="vb-tpl-preview">{{ String(tpl.content || '').slice(0, 180) }}</pre>
              </div>
              <div class="vb-tpl-actions">
                <button type="button" class="btn btn-ghost btn-sm" @click="createDraftFromTemplate(tpl)">以此新建草稿</button>
                <button type="button" class="btn btn-danger btn-sm" @click="removeTemplate(tpl)">删除</button>
              </div>
            </div>
          </div>

          <div v-if="tplDialogOpen" class="vb-modal-mask" @click.self="tplDialogOpen = false">
            <div class="vb-modal vb-tpl-modal">
              <div class="vb-modal-head">
                <strong>{{ tplForm.id ? '编辑文章模板' : '新建文章模板' }}</strong>
                <button type="button" class="vb-modal-close" @click="tplDialogOpen = false" aria-label="关闭">✕</button>
              </div>
              <form class="vb-modal-body" @submit.prevent="saveTemplate">
                <label class="field"><span>模板名称 *</span><input v-model="tplForm.name" placeholder="如：技术笔记" required /></label>
                <label class="field"><span>描述</span><input v-model="tplForm.description" placeholder="模板用途说明" /></label>
                <label class="field"><span>Markdown 模板内容</span><textarea v-model="tplForm.content" rows="8" placeholder="## 背景&#10;&#10;..."></textarea></label>
                <div class="vb-modal-foot">
                  <button type="button" class="btn btn-ghost" @click="tplDialogOpen = false">取消</button>
                  <button type="submit" class="btn btn-primary">保存模板</button>
                </div>
              </form>
            </div>
          </div>
        </template>

        <!-- 项目快捷方式 -->
        <template v-else-if="tab === 'projects'">
          <div class="admin-panel">
            <h3 class="admin-panel-title">{{ projectForm.id ? '编辑项目' : '新增项目（首页快捷方式）' }}</h3>
            <p class="admin-panel-desc">项目会展示在首页下方快捷方式区域，支持上传自定义图标。</p>
            <form class="admin-form-grid" @submit.prevent="saveProject">
              <label class="field"><span>项目名称 *</span><input v-model="projectForm.title" placeholder="如：TrailSnap" required /></label>
              <label class="field"><span>排序（越小越靠前）</span><input v-model.number="projectForm.sort_order" type="number" /></label>
              <label class="field"><span>图标文字（无图片时显示）</span><input v-model="projectForm.icon_text" placeholder="如：✦ 或 R" /></label>
              <div class="field">
                <ImageUpload v-model="projectForm.icon_url" title="项目图标" tip="点击上传或拖拽图片" />
                <button type="button" class="btn btn-ghost btn-sm" style="margin-top: 6px" @click="openMediaPicker('project_icon')">从文件管理选用</button>
              </div>
              <label class="field span-2"><span>项目简介</span><textarea v-model="projectForm.description" rows="2" placeholder="一句话介绍这个项目"></textarea></label>
              <label class="field"><span>链接地址</span><input v-model="projectForm.link" placeholder="/blog 或 https://..." /></label>
              <label class="field"><span>链接文案</span><input v-model="projectForm.link_text" placeholder="查看详情" /></label>
              <div class="admin-panel-actions span-2" style="margin: 0">
                <button type="submit" class="btn btn-primary">{{ projectForm.id ? '保存修改' : '添加项目' }}</button>
                <button v-if="projectForm.id" type="button" class="btn btn-ghost" @click="resetProjectForm">取消</button>
              </div>
            </form>
          </div>
          <div class="admin-panel">
            <table class="data-table">
              <thead><tr><th>图标</th><th>名称</th><th>简介</th><th>链接</th><th>排序</th><th>操作</th></tr></thead>
              <tbody>
                <tr v-for="p in projectList" :key="p.id">
                  <td>
                    <img v-if="p.icon_url" :src="p.icon_url" style="width: 32px; height: 32px; border-radius: 6px; object-fit: cover" />
                    <span v-else>{{ p.icon_text || '✦' }}</span>
                  </td>
                  <td><strong>{{ p.title }}</strong></td>
                  <td class="muted" style="max-width: 300px">{{ p.description }}</td>
                  <td class="muted">{{ p.link }}</td>
                  <td>{{ p.sort_order }}</td>
                  <td>
                    <div class="row-actions">
                      <button type="button" class="btn btn-ghost btn-sm" @click="editProject(p)">编辑</button>
                      <button type="button" class="btn btn-danger btn-sm" @click="removeProject(p)">删除</button>
                    </div>
                  </td>
                </tr>
                <tr v-if="!projectList.length"><td colspan="6" class="muted" style="text-align: center; padding: 30px">暂无项目</td></tr>
              </tbody>
            </table>
          </div>
        </template>

        <!-- 联系方式 -->
        <template v-else-if="tab === 'contacts'">
          <div class="admin-panel">
            <h3 class="admin-panel-title">{{ contactForm.id ? '编辑联系方式' : '新增联系方式' }}</h3>
            <p class="admin-panel-desc">配置会直接显示在博客右侧作者卡片与「联系我」弹窗：链接可跳转、图片可点击放大、文本可一键复制。</p>
            <form class="admin-form-grid" @submit.prevent="saveContact">
              <label class="field"><span>名称 *</span><input v-model="contactForm.label" placeholder="如：邮箱 / 微信 / GitHub" required /></label>
              <label class="field">
                <span>类型</span>
                <select v-model="contactForm.type">
                  <option value="text">文本（点击复制）</option>
                  <option value="link">链接（点击跳转）</option>
                  <option value="image">图片 / 二维码（点击放大）</option>
                </select>
              </label>
              <label v-if="contactForm.type !== 'image'" class="field span-2">
                <span>{{ contactForm.type === 'link' ? '链接地址 *' : '内容 *' }}</span>
                <input
                  v-model="contactForm.value"
                  :placeholder="contactForm.type === 'link' ? 'https://... 或 mailto:...' : '如：微信号 / QQ 号'"
                  required
                />
              </label>
              <div v-else class="field span-2">
                <span>图片地址 *（可上传或粘贴 URL）</span>
                <div class="vb-contact-upload">
                  <input v-model="contactForm.value" placeholder="上传图片后自动填入，或填写图片 URL" required />
                  <label class="btn btn-ghost btn-sm">
                    上传图片
                    <input type="file" accept="image/*" hidden @change="uploadContactImage" />
                  </label>
                </div>
                <img v-if="contactForm.value" :src="contactForm.value" alt="联系方式图片预览" class="vb-contact-thumb" />
              </div>
              <div class="admin-panel-actions" style="margin: 0">
                <button type="submit" class="btn btn-primary">{{ contactForm.id ? '保存修改' : '添加联系方式' }}</button>
                <button v-if="contactForm.id" type="button" class="btn btn-ghost" @click="resetContactForm">取消</button>
              </div>
            </form>
          </div>
          <div class="admin-panel">
            <table class="data-table">
              <thead><tr><th>名称</th><th>类型</th><th>内容</th><th>操作</th></tr></thead>
              <tbody>
                <tr v-for="c in contactList" :key="c.id">
                  <td><strong>{{ c.label }}</strong></td>
                  <td class="muted">{{ c.type === 'link' ? '链接' : c.type === 'image' ? '图片' : '文本' }}</td>
                  <td class="muted">
                    <img v-if="c.type === 'image'" :src="c.value" :alt="c.label" class="vb-contact-thumb" />
                    <a v-else-if="c.type === 'link'" :href="c.value" target="_blank" rel="noopener noreferrer">{{ c.value }}</a>
                    <span v-else>{{ c.value }}</span>
                  </td>
                  <td>
                    <div class="row-actions">
                      <button type="button" class="btn btn-ghost btn-sm" @click="editContact(c)">编辑</button>
                      <button type="button" class="btn btn-danger btn-sm" @click="removeContact(c)">删除</button>
                    </div>
                  </td>
                </tr>
                <tr v-if="!contactList.length"><td colspan="4" class="muted" style="text-align: center; padding: 30px">暂无联系方式</td></tr>
              </tbody>
            </table>
          </div>
        </template>

        <!-- 评论审核（对齐 VanBlog Comments.tsx） -->
        <template v-else-if="tab === 'comments'">
          <div class="admin-panel">
            <div class="vb-toolbar">
              <div class="vb-toolbar-left">
                <input v-model="commentQuery" class="vb-input" placeholder="搜索评论者或内容…" @input="commentPage = 1" />
                <select v-model="commentStatus" class="vb-select" @change="commentPage = 1">
                  <option value="all">全部状态</option>
                  <option value="pending">待审</option>
                  <option value="approved">已通过</option>
                  <option value="spam">垃圾评论</option>
                </select>
              </div>
              <div class="vb-toolbar-right"><span class="muted" style="font-size: 12.5px">共 {{ filteredComments.length }} 条</span></div>
            </div>
            <table class="data-table">
              <thead><tr><th>评论者</th><th>文章</th><th>内容</th><th>状态</th><th>时间</th><th>操作</th></tr></thead>
              <tbody>
                <tr v-for="c in pagedComments" :key="c.id">
                  <td><strong>{{ c.author }}</strong><div class="muted" style="font-size: 11.5px">{{ c.email }}</div></td>
                  <td class="muted">{{ c.post_title }}</td>
                  <td style="white-space: pre-wrap">{{ c.content }}</td>
                  <td><span class="status-badge" :class="`status-${c.status}`">{{ c.status }}</span></td>
                  <td class="muted">{{ formatDate(c.created_at, true) }}</td>
                  <td>
                    <div class="row-actions">
                      <button v-if="c.status !== 'approved'" type="button" class="btn btn-ghost btn-sm" @click="setCommentStatus(c, 'approved')">通过</button>
                      <button v-if="c.status !== 'pending'" type="button" class="btn btn-ghost btn-sm" @click="setCommentStatus(c, 'pending')">待审</button>
                      <button type="button" class="btn btn-danger btn-sm" @click="removeComment(c)">删除</button>
                    </div>
                  </td>
                </tr>
                <tr v-if="!pagedComments.length"><td colspan="6" class="muted" style="text-align: center; padding: 30px">暂无评论</td></tr>
              </tbody>
            </table>
            <div v-if="filteredComments.length > pageSize" class="vb-pager">
              <button type="button" class="btn btn-ghost btn-sm" :disabled="commentPage <= 1" @click="commentPage--">上一页</button>
              <span>{{ commentPage }} / {{ Math.ceil(filteredComments.length / pageSize) }}</span>
              <button type="button" class="btn btn-ghost btn-sm" :disabled="commentPage * pageSize >= filteredComments.length" @click="commentPage++">下一页</button>
            </div>
          </div>
        </template>

        <!-- 文件管理 -->
        <template v-else-if="tab === 'media'">
          <div class="admin-panel">
            <p v-if="mediaPickTarget" class="muted" style="margin: 0 0 14px; font-size: 13px">
              请选择一张图片，选用后会回填到对应的表单。
            </p>
            <MediaLibrary @pick="onMediaPick" />
          </div>
        </template>

        <!-- 首页文案 -->
        <template v-else-if="tab === 'hero'">
          <div class="admin-panel">
            <h3 class="admin-panel-title">首页 Hero 动态文案</h3>
            <p class="admin-panel-desc">这里修改的内容会实时同步到简约首页，无需改代码。</p>
            <div class="admin-form-grid">
              <label class="field"><span>问候前缀</span><input v-model="heroForm.hero_greeting" placeholder="Hi, I'm" /></label>
              <label class="field"><span>加粗昵称</span><input v-model="heroForm.hero_name" placeholder="星途" /></label>
              <label class="field"><span>挥手表情</span><input v-model="heroForm.hero_wave" placeholder="👋" /></label>
              <label class="field"><span>主标题（大字）</span><input v-model="heroForm.hero_title" placeholder="An undergraduate student" /></label>
              <label class="field span-2"><span>副标题</span><input v-model="heroForm.hero_subtitle" /></label>
              <label class="field span-2"><span>底部标语</span><input v-model="heroForm.hero_tagline" placeholder="以代码为舟，驶向星途。" /></label>
              <label class="field"><span>品牌卡片第一行</span><input v-model="heroForm.hero_badge_line1" placeholder="码上" /></label>
              <label class="field"><span>品牌卡片第二行</span><input v-model="heroForm.hero_badge_line2" placeholder="星途" /></label>
              <label class="field"><span>品牌卡片英文</span><input v-model="heroForm.hero_badge_en" placeholder="CODE · ORBIT · JOURNEY" /></label>
              <div class="field">
                <ImageUpload v-model="heroForm.hero_badge_image" title="自定义品牌图（留空用文字卡片）" />
                <button type="button" class="btn btn-ghost btn-sm" style="margin-top: 6px" @click="openMediaPicker('hero_badge_image')">从文件管理选用</button>
              </div>
            </div>
          </div>

          <div class="admin-panel">
            <h3 class="admin-panel-title">三个快捷入口与站点身份</h3>
            <p class="admin-panel-desc">控制首页左上角站点名、三个图标入口以及博客侧边栏作者信息。</p>
            <div class="admin-form-grid">
              <label class="field"><span>站点名称（左上角）</span><input v-model="heroForm.site_title" /></label>
              <label class="field"><span>博主名称（页脚 / 博客作者卡）</span><input v-model="heroForm.author_name" /></label>
              <label class="field span-2"><span>作者简介（博客侧边栏）</span><input v-model="heroForm.author_bio" /></label>
              <label class="field"><span>GitHub 入口（第一个图标）</span><input v-model="heroForm.github_url" /></label>
              <label class="field"><span>第二个图标「联系我」</span><input value="弹出联系方式清单（在「✉ 联系方式」中配置多条）" disabled /></label>
              <label class="field"><span>博客入口（第三个图标）</span><input v-model="heroForm.blog_url" placeholder="/blog" /></label>
              <label class="field"><span>页脚「本站源码」链接（留空隐藏）</span><input v-model="heroForm.source_url" placeholder="https://github.com/..." /></label>
              <label class="field span-2"><span>联系邮箱</span><input v-model="heroForm.email" /></label>
            </div>
            <div class="admin-panel-actions">
              <button type="button" class="btn btn-primary" :disabled="savingHero" @click="saveHero">
                {{ savingHero ? '保存中…' : '保存首页文案' }}
              </button>
            </div>
          </div>
        </template>

        <!-- 图床设置 -->
        <template v-else-if="tab === 'storage'">
          <div class="admin-panel">
            <h3 class="admin-panel-title">图片存储</h3>
            <p class="admin-panel-desc">
              本地图床存到 <code>msxtbackend/uploads/</code>；Cloudflare R2 免费额度为 10 GB 存储 / 100 万次写 / 1000 万次读，出口流量永久免费。
            </p>
            <div class="admin-form-grid">
              <label class="field">
                <span>存储方式</span>
                <select v-model="storageForm.storage_type">
                  <option value="local">本地存储（/uploads）</option>
                  <option value="r2">Cloudflare R2（S3 兼容）</option>
                </select>
              </label>
              <template v-if="storageForm.storage_type === 'r2'">
                <label class="field">
                  <span>S3 Endpoint</span>
                  <input v-model="storageForm.r2_endpoint" placeholder="https://&lt;ACCOUNT_ID&gt;.r2.cloudflarestorage.com" />
                </label>
                <label class="field">
                  <span>S3 Region</span>
                  <input v-model="storageForm.r2_region" placeholder="auto" />
                </label>
                <label class="field"><span>Bucket 名称</span><input v-model="storageForm.r2_bucket" placeholder="blog-images" /></label>
                <label class="field"><span>公开访问前缀 URL</span><input v-model="storageForm.r2_public_base_url" placeholder="https://img.example.com" /></label>
                <label class="field"><span>Access Key ID</span><input v-model="storageForm.r2_access_key_id" /></label>
                <label class="field">
                  <span>Secret Access Key {{ storageForm.r2_secret_key_set ? '（已保存，留空不改）' : '' }}</span>
                  <PasswordInput v-model="r2SecretInput" placeholder="仅创建令牌时显示一次" />
                </label>
              </template>
            </div>
            <p v-if="storageForm.storage_type === 'r2'" class="admin-panel-desc" style="margin: 14px 0 0">
              在 Cloudflare → R2 → 管理 API 令牌创建「对象读写」权限令牌；桶设置里绑定 <code>img.你的域名.com</code> 后填入「公开访问前缀 URL」。图片会上传到 <code>images/</code> 前缀下。
            </p>
            <div class="admin-panel-actions">
              <button
                v-if="storageForm.storage_type === 'r2'"
                type="button"
                class="btn btn-ghost"
                :disabled="testingStorage"
                @click="testStorage"
              >
                {{ testingStorage ? '测试中…' : '测试 R2 连接' }}
              </button>
              <button type="button" class="btn btn-primary" :disabled="savingStorage" @click="saveStorage">
                {{ savingStorage ? '保存中…' : '保存图床设置' }}
              </button>
            </div>
          </div>
        </template>

        <!-- 站点设置（对齐 VanBlog Settings.tsx：左侧分类导航 + 右侧铺满卡片） -->
        <template v-else-if="tab === 'settings'">
          <div class="settings-layout">
            <aside class="admin-panel settings-nav">
              <div class="settings-nav-title">设置分类</div>
              <button
                v-for="s in settingsSections"
                :key="s.id"
                type="button"
                :class="{ active: settingsActive === s.id }"
                @click="gotoSettingsSection(s.id)"
              >{{ s.label }}</button>
            </aside>

            <div class="settings-sections">
              <div id="settings-basic" class="admin-panel settings-section">
                <h3 class="admin-panel-title">基础设置</h3>
                <p class="admin-panel-desc">站点标题与副标题会显示在博客页面、浏览器标签和 SEO 信息中。</p>
                <div class="admin-form-grid">
                  <label class="field"><span>站点标题</span><input v-model="settingsForm.site_title" /></label>
                  <label class="field"><span>站点副标题</span><input v-model="settingsForm.site_subtitle" /></label>
                  <label class="field"><span>每页文章数</span><input v-model.number="settingsForm.posts_per_page" type="number" min="1" max="50" /></label>
                </div>
                <div class="admin-panel-actions">
                  <button type="button" class="btn btn-primary" :disabled="savingSettings" @click="saveSettings">
                    {{ savingSettings ? '保存中…' : '保存基础设置' }}
                  </button>
                </div>
              </div>

              <div id="settings-author" class="admin-panel settings-section">
                <h3 class="admin-panel-title">博主信息</h3>
                <p class="admin-panel-desc">用于博客作者卡片、页脚署名与文章作者展示。</p>
                <div class="admin-form-grid">
                  <label class="field"><span>博主昵称</span><input v-model="settingsForm.author_name" /></label>
                  <label class="field"><span>联系邮箱</span><input v-model="settingsForm.email" /></label>
                  <label class="field span-2"><span>个人简介</span><textarea v-model="settingsForm.author_bio" rows="3"></textarea></label>
                  <div class="field">
                    <ImageUpload v-model="settingsForm.author_avatar" title="博主头像" />
                    <button type="button" class="btn btn-ghost btn-sm" style="margin-top: 6px" @click="openMediaPicker('author_avatar')">从文件管理选用</button>
                  </div>
                  <label class="field"><span>GitHub 地址</span><input v-model="settingsForm.github_url" /></label>
                  <div class="field span-2">
                    <span>作者卡片顶部横幅（可选，留空使用默认）</span>
                    <ImageUpload v-model="settingsForm.author_banner" title="卡片横幅" />
                    <button type="button" class="btn btn-ghost btn-sm" style="margin-top: 6px" @click="openMediaPicker('author_banner')">从文件管理选用</button>
                  </div>
                </div>
                <div class="admin-panel-actions">
                  <button type="button" class="btn btn-primary" :disabled="savingSettings" @click="saveSettings">
                    {{ savingSettings ? '保存中…' : '保存博主信息' }}
                  </button>
                </div>
              </div>

              <div id="settings-footer" class="admin-panel settings-section">
                <h3 class="admin-panel-title">页脚与备案</h3>
                <p class="admin-panel-desc">备案号会显示在博客页脚；「本站源码」链接可在「首页文案」中配置。</p>
                <div class="admin-form-grid">
                  <label class="field"><span>ICP 备案号（可选）</span><input v-model="settingsForm.icp" /></label>
                </div>
                <div class="admin-panel-actions">
                  <button type="button" class="btn btn-primary" :disabled="savingSettings" @click="saveSettings">
                    {{ savingSettings ? '保存中…' : '保存页脚设置' }}
                  </button>
                </div>
              </div>

              <div id="settings-comment" class="admin-panel settings-section">
                <h3 class="admin-panel-title">评论设置</h3>
                <p class="admin-panel-desc">控制访客评论的展示策略。</p>
                <label class="checkbox-row">
                  <input v-model="settingsForm.comment_moderation" type="checkbox" />
                  <span>开启评论审核（新评论需后台通过后才会公开展示）</span>
                </label>
                <div class="admin-panel-actions">
                  <button type="button" class="btn btn-primary" :disabled="savingSettings" @click="saveSettings">
                    {{ savingSettings ? '保存中…' : '保存评论设置' }}
                  </button>
                </div>
              </div>

              <div id="settings-password" class="admin-panel settings-section">
                <h3 class="admin-panel-title">账号安全</h3>
                <p class="admin-panel-desc">绑定管理员邮箱后即可使用邮箱验证码登录；邮箱绑定为可选项，不影响后台使用。</p>
                <div class="admin-form-grid">
                  <label class="field">
                    <span>已绑定邮箱</span>
                    <input :value="user?.email || '尚未绑定'" disabled />
                  </label>
                  <label class="field">
                    <span>邮箱登录状态</span>
                    <input :value="user?.email_bound ? '已启用' : '未启用（需先绑定邮箱）'" disabled />
                  </label>
                  <label class="field"><span>原密码</span><PasswordInput v-model="pwdForm.old_password" autocomplete="current-password" /></label>
                  <label class="field"><span>新密码（至少 6 位）</span><PasswordInput v-model="pwdForm.new_password" autocomplete="new-password" /></label>
                </div>
                <div class="admin-panel-actions">
                  <button type="button" class="btn btn-ghost" @click="changePassword">更新密码</button>
                  <RouterLink :to="`${ADMIN_ENTRY}/setup`" class="btn btn-primary">{{ user?.email_bound ? '更换绑定邮箱' : '立即绑定邮箱' }}</RouterLink>
                </div>
              </div>
            </div>
          </div>
        </template>
      </template>
    </div>
  </div>
</template>
