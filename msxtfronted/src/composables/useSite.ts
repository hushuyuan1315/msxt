import { ref } from 'vue'
import { ADMIN_ENTRY } from '@/config'
import {
  api,
  bootstrapCacheFresh,
  cachedBootstrap,
  getSnapshot,
  getToken,
  loadSnapshot,
  saveBootstrapCache,
  setToken,
  type AuthConfig,
  type AuthUser,
  type Category,
  type Contact,
  type Project,
  type SiteSettings,
  type SiteStats,
  type Tag,
} from '@/api'

const defaultSettings: SiteSettings = {
  site_title: '码上星途',
  site_subtitle: '以代码为舟，驶向星途',
  author_name: '星途',
  author_bio: '在校攻城狮 · 热爱 Rust 与前端工程',
  author_avatar: '',
  author_banner: '',
  github_url: 'https://github.com',
  email: 'hello@msxt.dev',
  icp: '',
  comment_moderation: false,
  posts_per_page: 8,
  hero_greeting: "Hi, I'm",
  hero_name: '星途',
  hero_wave: '👋',
  hero_title: 'An undergraduate student',
  hero_subtitle: 'studying computer science with a research focus on databases.',
  hero_tagline: '以代码为舟，驶向星途。',
  hero_badge_line1: '码上',
  hero_badge_line2: '星途',
  hero_badge_en: 'CODE · ORBIT · JOURNEY',
  hero_badge_image: '',
  contact_url: '',
  blog_url: '/blog',
  source_url: 'https://github.com',
}

export interface ThemeColor {
  name: string
  label: string
  primary: string
  rgb: string
}

export const themeColors: ThemeColor[] = [
  { name: 'mint', label: '薄荷绿', primary: '#10B981', rgb: '16, 185, 129' },
  { name: 'sky', label: '天空蓝', primary: '#0EA5E9', rgb: '14, 165, 233' },
  { name: 'violet', label: '梦幻紫', primary: '#8B5CF6', rgb: '139, 92, 246' },
  { name: 'rose', label: '落日红', primary: '#F43F5E', rgb: '244, 63, 94' },
  { name: 'amber', label: '复古橘', primary: '#F59E0B', rgb: '245, 158, 11' },
]

export const settings = ref<SiteSettings>({ ...defaultSettings })
export const categories = ref<Category[]>([])
export const tags = ref<Tag[]>([])
export const projects = ref<Project[]>([])
export const contacts = ref<Contact[]>([])
export const stats = ref<SiteStats>({
  posts: 0,
  categories: 0,
  tags: 0,
  comments: 0,
  views: 0,
  likes: 0,
  words: 0,
  visitors: 0,
  site_views: 0,
})
export const theme = ref<'light' | 'dark'>('light')
export const themeColor = ref<ThemeColor>(themeColors[0])
export const user = ref<AuthUser | null>(null)
export const authConfig = ref<AuthConfig>({
  image_captcha: true,
  slide_captcha: true,
  mail_enabled: true,
  turnstile_site_key: '',
})
export const toast = ref<{ text: string; type: 'success' | 'error' | 'info' } | null>(null)

let toastTimer: ReturnType<typeof setTimeout> | null = null
let siteLoaded = false

export function notify(text: string, type: 'success' | 'error' | 'info' = 'info') {
  toast.value = { text, type }
  if (toastTimer) clearTimeout(toastTimer)
  toastTimer = setTimeout(() => {
    toast.value = null
  }, 3200)
}

export function applyThemeColor(color: ThemeColor) {
  themeColor.value = color
  document.documentElement.style.setProperty('--theme-primary', color.primary)
  document.documentElement.style.setProperty('--theme-rgb', color.rgb)
  localStorage.setItem('msxt_theme_color', color.name)
}

export function initTheme() {
  const saved = localStorage.getItem('msxt_theme')
  const preferred =
    saved === 'dark' || saved === 'light'
      ? saved
      : window.matchMedia('(prefers-color-scheme: dark)').matches
        ? 'dark'
        : 'light'
  setTheme(preferred)
  const savedColor = localStorage.getItem('msxt_theme_color')
  applyThemeColor(themeColors.find((c) => c.name === savedColor) || themeColors[0])
}

export function setTheme(next: 'light' | 'dark') {
  theme.value = next
  document.documentElement.dataset.theme = next
  document.documentElement.classList.toggle('dark', next === 'dark')
  localStorage.setItem('msxt_theme', next)
}

export function toggleTheme() {
  setTheme(theme.value === 'dark' ? 'light' : 'dark')
}

function applyPublicData(data: {
  settings: SiteSettings
  categories: Category[]
  tags: Tag[]
  stats: SiteStats
  projects?: Project[]
  contacts?: Contact[]
  auth?: AuthConfig
}) {
  settings.value = data.settings
  categories.value = data.categories
  tags.value = data.tags
  stats.value = data.stats
  if (data.projects) projects.value = data.projects
  if (data.contacts) contacts.value = data.contacts
  if (data.auth) authConfig.value = data.auth
  document.title = data.settings.site_title
}

export async function loadSite(force = false) {
  if (siteLoaded && !force) return
  siteLoaded = true

  // 第 1 步：静态快照（Static Assets，0 次 Worker 请求），首屏立即可用
  const snap = (await loadSnapshot()) || getSnapshot() || cachedBootstrap()?.data
  if (snap) applyPublicData(snap)

  // 匿名访客已由静态快照覆盖全部公开数据，无需再打 Worker
  if (!getToken()) return
  if (window.location.pathname.startsWith(`${ADMIN_ENTRY}/login`)) return
  if (import.meta.env.VITE_STATIC_SNAPSHOT === '1') return

  // 管理员：最多每 5 分钟 1 次合并请求刷新动态数据（替代原来的 4~6 次）
  if (!force && bootstrapCacheFresh()) {
    const c = cachedBootstrap()
    if (c) applyPublicData(c.data)
    return
  }
  try {
    const fresh = await api.bootstrap()
    saveBootstrapCache(fresh)
    applyPublicData(fresh)
  } catch {
    // 离线或后端未启动时沿用静态快照
  }
}

export async function trackVisit() {
  // 后台访问与纯静态模式不写统计，避免消耗 Worker 请求
  if (window.location.pathname.startsWith(ADMIN_ENTRY)) return
  if (import.meta.env.VITE_STATIC_SNAPSHOT === '1') return
  const lastKey = 'msxt_last_track'
  const last = Number(localStorage.getItem(lastKey) || 0)
  if (last && Date.now() - last < 24 * 60 * 60 * 1000) return
  let visitorKey = localStorage.getItem('msxt_visitor_key') || ''
  if (!visitorKey) {
    visitorKey =
      typeof crypto !== 'undefined' && 'randomUUID' in crypto
        ? crypto.randomUUID()
        : `v-${Date.now()}-${Math.random().toString(36).slice(2, 12)}`
    localStorage.setItem('msxt_visitor_key', visitorKey)
  }
  try {
    const res = await api.trackVisit(visitorKey, window.location.pathname)
    localStorage.setItem(lastKey, String(Date.now()))
    stats.value.visitors = res.visitors
    stats.value.site_views = res.site_views
  } catch {
    // 失败不写入时间，下次可重试
  }
}

export async function restoreSession() {
  if (!getToken()) return
  try {
    user.value = await api.me()
  } catch {
    setToken('')
    user.value = null
  }
}

export function clearSession() {
  setToken('')
  user.value = null
}

export function useSite() {
  return {
    settings,
    categories,
    tags,
    projects,
    contacts,
    stats,
    theme,
    themeColor,
    themeColors,
    user,
    authConfig,
    toast,
    notify,
    toggleTheme,
    applyThemeColor,
    loadSite,
    trackVisit,
    restoreSession,
    clearSession,
  }
}
