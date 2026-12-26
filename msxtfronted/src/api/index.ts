import { ADMIN_ENTRY } from '@/config'

export interface Category {
  id: number
  name: string
  slug: string
  parent_id: number | null
  hidden: boolean
  sort_order: number
  post_count: number
  created_at: string
}

export interface ArticleTemplate {
  id: number
  name: string
  description: string
  content: string
  created_at: string
  updated_at: string
}

export interface PostSummary {
  id: number
  title: string
  slug: string
  summary: string
  cover_url: string
  category_name: string | null
  category_slug: string | null
  tags: string[]
  status: string
  pinned: boolean
  featured: boolean
  view_count: number
  like_count: number
  reading_time: number
  published_at: string | null
  created_at: string
  updated_at: string
}

export interface Post extends PostSummary {
  content: string
  category_id: number | null
}

export interface Comment {
  id: number
  post_id: number
  post_title: string | null
  post_slug: string | null
  author: string
  email: string
  website: string
  parent_id: number | null
  like_count: number
  device: string
  content: string
  status: string
  created_at: string
}

export interface ReactionItem {
  emoji: string
  count: number
}

export interface Tag {
  name: string
  count: number
}

export interface ArchivePost {
  title: string
  slug: string
  published_at: string | null
  category_name: string | null
}

export interface ArchiveGroup {
  year: string
  month: string
  label: string
  count: number
  posts: ArchivePost[]
}

export interface Paged<T> {
  items: T[]
  total: number
  page: number
  page_size: number
  total_pages: number
}

export interface SiteSettings {
  site_title: string
  site_subtitle: string
  author_name: string
  author_bio: string
  author_avatar: string
  author_banner: string
  github_url: string
  email: string
  icp: string
  comment_moderation: boolean
  posts_per_page: number
  hero_greeting: string
  hero_name: string
  hero_wave: string
  hero_title: string
  hero_subtitle: string
  hero_tagline: string
  hero_badge_line1: string
  hero_badge_line2: string
  hero_badge_en: string
  hero_badge_image: string
  contact_url: string
  blog_url: string
  source_url: string
  site_created_at?: string
}

export interface Project {
  id: number
  icon_url: string
  icon_text: string
  title: string
  description: string
  link_text: string
  link: string
  sort_order: number
  created_at: string
}

export interface ProjectPayload {
  icon_url?: string
  icon_text?: string
  title: string
  description?: string
  link_text?: string
  link?: string
  sort_order?: number
}

/** 联系方式：只有名称和内容 */
export interface Contact {
  id: number
  label: string
  value: string
  type: 'text' | 'link' | 'image'
}

export interface ContactPayload {
  label: string
  value: string
  type?: 'text' | 'link' | 'image'
}

export interface MediaItem {
  name: string
  url: string
  kind: 'image' | 'file'
  size: number
  modified: string
  storage: string
}

export interface SiteStats {
  posts: number
  categories: number
  tags: number
  comments: number
  views: number
  likes: number
  words: number
  visitors: number
  site_views: number
}

export interface AuthUser {
  id: number
  username: string
  display_name: string
  must_change_password: boolean
  email_bound: boolean
  email: string | null
}

export interface PostPayload {
  title: string
  slug?: string
  summary?: string
  content: string
  cover_url?: string
  category_id?: number | null
  tags?: string[]
  status?: string
  pinned?: boolean
  featured?: boolean
  published_at?: string | null
}

export interface CategoryPayload {
  name: string
  slug?: string
  parent_id?: number | null
  hidden?: boolean
  sort_order?: number
}

export interface TemplatePayload {
  name: string
  description?: string
  content?: string
}

export interface SettingsPayload extends Partial<SiteSettings> {}

const API_BASE = '/api'
const TOKEN_KEY = 'msxt_admin_token'
const SNAPSHOT_TTL_MS = 5 * 60 * 1000
const SNAPSHOT_CACHE_KEY = 'msxt_bootstrap_cache'
const STATIC_ONLY = import.meta.env.VITE_STATIC_SNAPSHOT === '1'

export interface AuthConfig {
  image_captcha: boolean
  slide_captcha: boolean
  mail_enabled: boolean
  turnstile_site_key: string
}

export interface StaticSnapshot {
  generated_at: string
  settings: SiteSettings
  categories: Category[]
  tags: Tag[]
  stats: SiteStats
  projects: Project[]
  contacts: Contact[]
  archive: ArchiveGroup[]
  posts: Post[]
  comments: Comment[]
  reactions?: Record<string, ReactionItem[]>
  auth: AuthConfig
}

/** 构建期静态快照：由 npm run snapshot 从 SQLite 导出，经 Static Assets 提供（0 次 Worker 请求） */
let snapshot: StaticSnapshot | null = null
let snapshotLoading: Promise<StaticSnapshot | null> | null = null

export function getSnapshot(): StaticSnapshot | null {
  return snapshot
}

/** 用线上 KV 已发布快照替换内存与本地缓存，使后续匿名 GET 全部读到最新数据 */
export function applySnapshot(data: StaticSnapshot): void {
  snapshot = data
  saveBootstrapCache(data)
}

export function loadSnapshot(): Promise<StaticSnapshot | null> {
  if (snapshot) return Promise.resolve(snapshot)
  if (snapshotLoading) return snapshotLoading
  // no-cache：始终向 Static Assets 校验 ETag，内容一变就能拿到新快照（0 次 Worker 请求）
  snapshotLoading = (async () => {
    const base: StaticSnapshot | null = await fetch('/data/bootstrap.json', { cache: 'no-cache' })
      .then((r) => (r.ok ? (r.json() as Promise<StaticSnapshot>) : null))
      .catch(() => null)
    // 匿名访客再发 1 次轻量 KV 读（不查 D1）：若管理员点过「发布公开快照」，立即用最新数据覆盖静态快照。
    // 已登录管理员本身走 /api/bootstrap 实时数据，无需这次请求；纯静态构建也跳过。
    let result = base
    if (base && !getToken() && !STATIC_ONLY && import.meta.env.VITE_STATIC_SNAPSHOT !== '1') {
      try {
        // 默认缓存策略：复用 Worker 返回的 private, max-age=60，命中浏览器缓存时可跳过本次请求；
        // 代价是管理员点「发布公开快照」后最多 60 秒全网可见，属可接受延迟
        const res = await fetch('/api/snapshot-live')
        if (res.status === 200) {
          const live = (await res.json()) as StaticSnapshot
          if (
            live &&
            live.generated_at &&
            Array.isArray(live.posts) &&
            (!base.generated_at || live.generated_at >= base.generated_at)
          ) {
            saveBootstrapCache(live)
            result = live
          }
        }
      } catch {
        // 离线或 Worker 异常时沿用构建期静态快照，博客仍可浏览
      }
    }
    snapshot = result
    return result
  })()
  return snapshotLoading
}

export function cachedBootstrap(): { data: StaticSnapshot; at: number } | null {
  try {
    const raw = localStorage.getItem(SNAPSHOT_CACHE_KEY)
    if (!raw) return null
    const parsed = JSON.parse(raw) as { data: StaticSnapshot; at: number }
    return parsed && parsed.data && parsed.at ? parsed : null
  } catch {
    return null
  }
}

export function saveBootstrapCache(data: StaticSnapshot): void {
  try {
    localStorage.setItem(SNAPSHOT_CACHE_KEY, JSON.stringify({ data, at: Date.now() }))
  } catch {
    // 隐私模式或配额不足时忽略
  }
}

export function bootstrapCacheFresh(): boolean {
  const c = cachedBootstrap()
  return Boolean(c && Date.now() - c.at < SNAPSHOT_TTL_MS)
}

function toSummary(p: Post): PostSummary {
  const { content: _content, category_id: _category_id, ...summary } = p
  return summary
}

function snapshotResult<T>(path: string): { hit: boolean; value: T } {
  if (!snapshot) return { hit: false, value: undefined as T }
  const [rawPath, query] = path.split('?')
  const p = rawPath.replace(/^\//, '')
  const params = new URLSearchParams(query || '')
  let value: unknown = undefined
  let hit = true
  switch (p) {
    case 'bootstrap':
    case 'settings':
      value = p === 'settings' ? snapshot.settings : snapshot
      break
    case 'categories':
      value = snapshot.categories
      break
    case 'tags':
      value = snapshot.tags
      break
    case 'stats':
      value = snapshot.stats
      break
    case 'projects':
      value = snapshot.projects
      break
    case 'contacts':
      value = snapshot.contacts
      break
    case 'archive':
      value = snapshot.archive
      break
    case 'auth/security/status':
      value = snapshot.auth
      break
    case 'posts': {
      const q = (params.get('q') || '').trim().toLowerCase()
      const category = (params.get('category') || '').trim().toLowerCase()
      const tag = (params.get('tag') || '').trim().toLowerCase()
      const page = Math.max(1, Number(params.get('page')) || 1)
      const pageSize = Math.max(1, Number(params.get('page_size')) || 10)
      let items = snapshot.posts.filter((x) => x.status === 'published')
      if (category) items = items.filter((x) => (x.category_slug || '').toLowerCase() === category)
      if (tag) items = items.filter((x) => x.tags.some((t) => t.toLowerCase() === tag))
      if (q) {
        items = items.filter((x) =>
          [x.title, x.summary, x.content, ...x.tags].join(' ').toLowerCase().includes(q),
        )
      }
      items = [...items].sort(
        (a, b) =>
          Number(!!b.pinned) - Number(!!a.pinned) ||
          Number(!!b.featured) - Number(!!a.featured) ||
          (b.published_at || b.created_at).localeCompare(a.published_at || a.created_at),
      )
      const total = items.length
      value = {
        items: items.slice((page - 1) * pageSize, page * pageSize).map(toSummary),
        total,
        page,
        page_size: pageSize,
        total_pages: Math.max(1, Math.ceil(total / pageSize)),
      } satisfies Paged<PostSummary>
      break
    }
    default: {
      const m = p.match(/^posts\/([^/]+)(\/comments)?$/)
      if (m && m[2]) {
        // 评论是强时效数据：常规部署必须实时回源 D1；仅纯静态构建（无后端）才回退快照
        if (STATIC_ONLY) {
          const slug = decodeURIComponent(m[1])
          value = snapshot.comments
            .filter((c) => c.post_slug === slug)
            .map((c) => ({ ...c, email: '' }))
        } else {
          hit = false
        }
      } else if (m) {
        const slug = decodeURIComponent(m[1])
        value = snapshot.posts.find((x) => x.slug === slug && x.status === 'published')
        if (!value) value = null
      } else {
        hit = false
      }
    }
  }
  return { hit, value: value as T }
}

export function getToken(): string {
  return localStorage.getItem(TOKEN_KEY) || ''
}

export function setToken(token: string): void {
  if (token) localStorage.setItem(TOKEN_KEY, token)
  else localStorage.removeItem(TOKEN_KEY)
}

export class ApiError extends Error {
  status: number
  constructor(message: string, status: number) {
    super(message)
    this.status = status
  }
}

function apiUrl(path: string): string {
  const isAdminApi = path.startsWith('/auth/') || path.startsWith('/admin/') || path === '/settings'
  return isAdminApi ? `${ADMIN_ENTRY}${API_BASE}${path}` : `${API_BASE}${path}`
}

async function request<T>(path: string, options: RequestInit = {}): Promise<T> {
  const token = getToken()
  // 匿名访客优先使用快照，评论等动态数据例外；已登录管理员走实时接口以立即看到编辑结果
  if ((!options.method || options.method.toUpperCase() === 'GET') && (STATIC_ONLY || !token)) {
    const cached = snapshotResult<T>(path)
    if (cached.hit) return cached.value
  }
  const headers = new Headers(options.headers)
  // 与后端 api_guard 对齐：管理接口要求可信客户端标识，防跨站简单请求
  headers.set('X-MSXT-Client', 'web')
  if (token) headers.set('Authorization', `Bearer ${token}`)
  if (options.body && !(options.body instanceof FormData) && !headers.has('Content-Type')) {
    headers.set('Content-Type', 'application/json')
  }
  const res = await fetch(apiUrl(path), { ...options, headers })
  if (res.status === 204) return undefined as T
  let data: unknown = null
  try {
    data = await res.json()
  } catch {
    data = null
  }
  if (!res.ok) {
    const msg = (data as { error?: string } | null)?.error || `请求失败 (${res.status})`
    if (res.status === 401 && !path.startsWith('/auth/login')) setToken('')
    throw new ApiError(msg, res.status)
  }
  return data as T
}

function qs(params: Record<string, string | number | undefined | null>): string {
  const sp = new URLSearchParams()
  for (const [k, v] of Object.entries(params)) {
    if (v !== undefined && v !== null && v !== '') sp.set(k, String(v))
  }
  const s = sp.toString()
  return s ? `?${s}` : ''
}

export interface StorageConfig {
  storage_type: 'local' | 'r2'
  r2_endpoint: string
  r2_region: string
  r2_bucket: string
  r2_access_key_id: string
  r2_secret_key_set: boolean
  r2_public_base_url: string
}

export interface QuotaMetric {
  used?: number
  used_bytes?: number
  used_gb?: number
  free?: number
  free_gb?: number
  warn?: number
  warn_bytes?: number
  hard?: number
  hard_bytes?: number
  percent_of_free: number
}

export interface QuotaStatus {
  month: string
  protected: boolean
  audited?: boolean
  mail_alerts: boolean
  storage: QuotaMetric
  class_a: QuotaMetric
  class_b: QuotaMetric
}

export interface SlideResult {
  token: string
  offset: number
  trace: [number, number][]
}

export interface StoragePayload {
  storage_type: 'local' | 'r2'
  r2_endpoint?: string
  r2_region?: string
  r2_bucket?: string
  r2_access_key_id?: string
  r2_secret_access_key?: string
  r2_public_base_url?: string
}

export const api = {
  health: () => request<{ status: string; version: string }>('/health'),
  bootstrap: () => request<StaticSnapshot>('/bootstrap'),

  settings: () => request<SiteSettings>('/settings'),
  updateSettings: (payload: SettingsPayload) =>
    request<SiteSettings>('/settings', { method: 'PUT', body: JSON.stringify(payload) }),

  login: (payload: {
    username: string
    password: string
    captcha_id: string
    captcha_code: string
    turnstile_token?: string
  }) =>
    request<{ token: string; user: AuthUser }>('/auth/login', {
      method: 'POST',
      body: JSON.stringify(payload),
    }),
  captcha: () => request<{ id: string; image: string }>('/auth/captcha'),
  slide: () =>
    request<{
      token: string
      background: string
      piece: string
      width: number
      height: number
      piece_size: number
      piece_y?: number
    }>('/auth/slide'),
  securityStatus: () =>
    request<{
      image_captcha: boolean
      slide_captcha: boolean
      mail_enabled: boolean
      turnstile_site_key: string
    }>('/auth/security/status'),
  sendEmailCode: (payload: {
    email: string
    slide_token: string
    slide_offset: number
    slide_trace: [number, number][]
    turnstile_token?: string
  }) =>
    request<{ ok: boolean; message: string }>('/auth/email/code', {
      method: 'POST',
      body: JSON.stringify(payload),
    }),
  emailLogin: (payload: {
    email: string
    code: string
    turnstile_token?: string
  }) =>
    request<{ token: string; user: AuthUser }>('/auth/email/login', {
      method: 'POST',
      body: JSON.stringify(payload),
    }),
  me: () => request<AuthUser>('/auth/me'),
  changePassword: (newPassword: string, oldPassword?: string) =>
    request<{ ok: boolean; token: string; user: AuthUser }>('/admin/change-password', {
      method: 'POST',
      body: JSON.stringify({ old_password: oldPassword, new_password: newPassword }),
    }),
  sendBindEmailCode: (payload: {
    email: string
    slide_token: string
    slide_offset: number
    slide_trace: [number, number][]
    turnstile_token?: string
  }) =>
    request<{ ok: boolean }>('/admin/email/bind-code', {
      method: 'POST',
      body: JSON.stringify(payload),
    }),
  bindEmail: (email: string, code: string) =>
    request<{ ok: boolean; email: string; token: string; user: AuthUser }>('/admin/email/bind', {
      method: 'POST',
      body: JSON.stringify({ email, code }),
    }),

  posts: (params: {
    page?: number
    page_size?: number
    category?: string
    tag?: string
    q?: string
    sort?: string
  } = {}) => request<Paged<PostSummary>>(`/posts${qs(params)}`),

  post: (slug: string) => request<Post>(`/posts/${encodeURIComponent(slug)}`),
  likePost: (slug: string, liked: boolean) =>
    request<{ like_count: number; liked: boolean }>(`/posts/${encodeURIComponent(slug)}/like`, {
      method: 'POST',
      body: JSON.stringify({ liked }),
    }),

  postComments: (slug: string) =>
    request<Comment[]>(`/posts/${encodeURIComponent(slug)}/comments`),
  addComment: (
    slug: string,
    payload: { author: string; email?: string; website?: string; parent_id?: number | null; device?: string; content: string },
  ) =>
    request<Comment>(`/posts/${encodeURIComponent(slug)}/comments`, {
      method: 'POST',
      body: JSON.stringify(payload),
    }),
  likeComment: (id: number, liked: boolean) =>
    request<{ id: number; like_count: number }>(`/comments/${id}/like`, {
      method: 'POST',
      body: JSON.stringify({ liked }),
    }),
  reactions: (slug: string) =>
    request<ReactionItem[]>(`/posts/${encodeURIComponent(slug)}/reactions`),
  react: (slug: string, emoji: string, liked: boolean) =>
    request<ReactionItem[]>(`/posts/${encodeURIComponent(slug)}/reactions`, {
      method: 'POST',
      body: JSON.stringify({ emoji, liked }),
    }),

  categories: (includeHidden = false) =>
    request<Category[]>(includeHidden ? '/categories?all=1' : '/categories'),
  tags: () => request<Tag[]>('/tags'),
  archive: () => request<ArchiveGroup[]>('/archive'),
  stats: () => request<SiteStats>('/stats'),

  adminPosts: () => request<PostSummary[]>('/admin/posts'),
  adminPost: (id: number) => request<Post>(`/admin/posts/${id}`),
  snapshotStatus: () =>
    request<{ mode: string; published_at: string | null; post_count: number }>('/admin/snapshot/status'),
  publishSnapshot: () =>
    request<{
      mode: string
      published: boolean
      generated_at?: string
      posts?: number
      message?: string
    }>('/admin/snapshot/publish', { method: 'POST' }),
  createPost: (payload: PostPayload) =>
    request<Post>('/admin/posts', { method: 'POST', body: JSON.stringify(payload) }),
  updatePost: (id: number, payload: PostPayload) =>
    request<Post>(`/admin/posts/${id}`, { method: 'PUT', body: JSON.stringify(payload) }),
  updatePostStatus: (id: number, status: string) =>
    request<PostSummary>(`/admin/posts/${id}/status`, {
      method: 'PATCH',
      body: JSON.stringify({ status }),
    }),
  deletePost: (id: number) => request<void>(`/admin/posts/${id}`, { method: 'DELETE' }),

  createCategory: (payload: CategoryPayload) =>
    request<Category>('/admin/categories', { method: 'POST', body: JSON.stringify(payload) }),
  updateCategory: (id: number, payload: Partial<CategoryPayload>) =>
    request<Category>(`/admin/categories/${id}`, { method: 'PUT', body: JSON.stringify(payload) }),
  reorderCategories: (ids: number[]) =>
    request<{ ok: boolean }>('/admin/categories', {
      method: 'PUT',
      body: JSON.stringify({ ids }),
    }),
  deleteCategory: (id: number) =>
    request<void>(`/admin/categories/${id}`, { method: 'DELETE' }),

  templates: () => request<ArticleTemplate[]>('/admin/templates'),
  createTemplate: (payload: TemplatePayload) =>
    request<ArticleTemplate>('/admin/templates', { method: 'POST', body: JSON.stringify(payload) }),
  updateTemplate: (id: number, payload: Partial<TemplatePayload>) =>
    request<ArticleTemplate>(`/admin/templates/${id}`, { method: 'PUT', body: JSON.stringify(payload) }),
  deleteTemplate: (id: number) =>
    request<void>(`/admin/templates/${id}`, { method: 'DELETE' }),

  resetDemo: () =>
    request<Record<string, number | boolean>>('/admin/reset-demo', { method: 'POST' }),

  adminComments: () => request<Comment[]>('/admin/comments'),
  updateCommentStatus: (id: number, status: string) =>
    request<Comment>(`/admin/comments/${id}`, {
      method: 'PATCH',
      body: JSON.stringify({ status }),
    }),
  deleteComment: (id: number) => request<void>(`/admin/comments/${id}`, { method: 'DELETE' }),

  projects: () => request<Project[]>('/projects'),
  contacts: () => request<Contact[]>('/contacts'),
  trackVisit: (visitorKey: string, path: string) =>
    request<{ visitors: number; site_views: number; today: string }>('/track', {
      method: 'POST',
      body: JSON.stringify({ visitor_key: visitorKey, path }),
    }),
  createContact: (payload: ContactPayload) =>
    request<Contact>('/admin/contacts', { method: 'POST', body: JSON.stringify(payload) }),
  updateContact: (id: number, payload: ContactPayload) =>
    request<Contact>(`/admin/contacts/${id}`, { method: 'PUT', body: JSON.stringify(payload) }),
  deleteContact: (id: number) => request<void>(`/admin/contacts/${id}`, { method: 'DELETE' }),
  clearVisits: () => request<{ visitors: number }>('/admin/visits', { method: 'DELETE' }),
  visitsTrend: (days = 14) =>
    request<{ days: number; grid: { date: string; uv: number; pv: number }[] }>(
      `/admin/visits/trend?days=${days}`,
    ),
  createProject: (payload: ProjectPayload) =>
    request<Project>('/admin/projects', { method: 'POST', body: JSON.stringify(payload) }),
  updateProject: (id: number, payload: ProjectPayload) =>
    request<Project>(`/admin/projects/${id}`, { method: 'PUT', body: JSON.stringify(payload) }),
  deleteProject: (id: number) => request<void>(`/admin/projects/${id}`, { method: 'DELETE' }),

  upload: async (file: File): Promise<{ url: string; storage: string }> => {
    const form = new FormData()
    form.append('file', file)
    return request<{ url: string; storage: string }>('/admin/upload', { method: 'POST', body: form })
  },
  uploadInit: (payload: { filename: string; total_size: number; chunk_size?: number; sha256: string }) =>
    request<{
      id: string; chunk_size: number; total_chunks: number; uploaded: number[];
      instant: boolean; url: string; storage: string; kind: string; sha256: string; size: number;
    }>('/admin/upload/init', { method: 'POST', body: JSON.stringify(payload) }),
  uploadStatus: (id: string) =>
    request<{ id: string; chunk_size: number; total_chunks: number; uploaded: number[]; done: boolean }>(
      `/admin/upload/status?id=${encodeURIComponent(id)}`,
    ),
  uploadChunk: (id: string, index: number, blob: Blob, chunkSha256?: string) => {
    const headers: Record<string, string> = { 'Content-Type': 'application/octet-stream' }
    if (chunkSha256) headers['X-Chunk-Sha256'] = chunkSha256
    return request<{ ok: boolean; index: number; uploaded: number; total_chunks: number }>(
      `/admin/upload/chunk?id=${encodeURIComponent(id)}&index=${index}`,
      { method: 'PUT', headers, body: blob },
    )
  },
  uploadComplete: (id: string) =>
    request<{ ok: boolean; url: string; storage: string; kind: string; sha256: string; size: number }>(
      `/admin/upload/complete?id=${encodeURIComponent(id)}`,
      { method: 'POST' },
    ),
  uploadAbort: (id: string) =>
    request<{ ok: boolean }>(`/admin/upload/abort?id=${encodeURIComponent(id)}`, { method: 'DELETE' }),
  media: () => request<MediaItem[]>('/admin/media'),
  deleteMedia: (name: string) =>
    request<{ ok: boolean }>(`/admin/media?name=${encodeURIComponent(name)}`, { method: 'DELETE' }),

  storage: () => request<StorageConfig>('/admin/storage'),
  updateStorage: (payload: StoragePayload) =>
    request<StorageConfig>('/admin/storage', { method: 'PUT', body: JSON.stringify(payload) }),
  testStorage: (payload: StoragePayload) =>
    request<{ ok: boolean; url: string }>('/admin/storage/test', {
      method: 'POST',
      body: JSON.stringify(payload),
    }),
  quota: () => request<QuotaStatus>('/admin/quota'),
}
