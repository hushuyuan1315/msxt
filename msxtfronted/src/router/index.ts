import { createRouter, createWebHistory } from 'vue-router'
import { api, getToken, setToken } from '@/api'
import { settings, user } from '@/composables/useSite'
import { ADMIN_ENTRY } from '@/config'

const router = createRouter({
  history: createWebHistory(),
  routes: [
    // 简约首页（memotrace 风格）
    { path: '/', name: 'home', component: () => import('@/views/LandingView.vue'), meta: { title: '首页', layout: 'landing' } },
    { path: '/project', name: 'project', component: () => import('@/views/ProjectView.vue'), meta: { title: '项目', layout: 'landing' } },
    { path: '/projects', redirect: '/project' },

    // VanBlog 风格博客区
    {
      path: '/blog',
      component: () => import('@/views/blog/BlogLayout.vue'),
      meta: { layout: 'blog' },
      children: [
        { path: '', name: 'blog-home', component: () => import('@/views/blog/BlogHomeView.vue'), meta: { title: '博客' } },
        { path: 'post/:slug', name: 'blog-post', component: () => import('@/views/blog/BlogPostView.vue'), meta: { title: '文章' } },
        { path: 'category', name: 'blog-categories', component: () => import('@/views/blog/BlogCategoryView.vue'), meta: { title: '分类' } },
        { path: 'category/:slug', name: 'blog-category', component: () => import('@/views/blog/BlogListView.vue'), meta: { title: '分类', mode: 'category' } },
        { path: 'tag', name: 'blog-tags', component: () => import('@/views/blog/BlogTagView.vue'), meta: { title: '标签' } },
        { path: 'tag/:name', name: 'blog-tag', component: () => import('@/views/blog/BlogListView.vue'), meta: { title: '标签', mode: 'tag' } },
        { path: 'timeline', name: 'blog-timeline', component: () => import('@/views/blog/BlogTimelineView.vue'), meta: { title: '时间线' } },
        { path: 'about', name: 'blog-about', component: () => import('@/views/blog/BlogAboutView.vue'), meta: { title: '关于' } },
        { path: 'search', name: 'blog-search', component: () => import('@/views/blog/BlogSearchView.vue'), meta: { title: '搜索' } },
      ],
    },

    // 旧路径兼容跳转
    { path: '/posts/:slug', redirect: (to) => `/blog/post/${to.params.slug}` },
    { path: '/categories/:slug', redirect: (to) => `/blog/category/${to.params.slug}` },
    { path: '/tags/:name', redirect: (to) => `/blog/tag/${to.params.name}` },
    { path: '/archive', redirect: '/blog/timeline' },
    { path: '/search', redirect: '/blog/search' },
    { path: '/about', redirect: '/blog/about' },

    // 管理后台
    { path: `${ADMIN_ENTRY}/login`, name: 'login', component: () => import('@/views/admin/LoginView.vue'), meta: { title: '登录', bare: true } },
    { path: `${ADMIN_ENTRY}/setup`, name: 'setup', component: () => import('@/views/admin/SetupView.vue'), meta: { title: '绑定管理员邮箱', bare: true, auth: true } },
    { path: ADMIN_ENTRY, name: 'dashboard', component: () => import('@/views/admin/DashboardView.vue'), meta: { title: '管理后台', bare: true, auth: true } },
    { path: `${ADMIN_ENTRY}/posts/new`, name: 'post-new', component: () => import('@/views/admin/PostEditorView.vue'), meta: { title: '写文章', bare: true, auth: true } },
    { path: `${ADMIN_ENTRY}/posts/:id/edit`, name: 'post-edit', component: () => import('@/views/admin/PostEditorView.vue'), meta: { title: '编辑文章', bare: true, auth: true } },
    { path: '/:pathMatch(.*)*', name: 'not-found', component: () => import('@/views/NotFoundView.vue'), meta: { title: '未找到' } },
  ],
  scrollBehavior(to, from, savedPosition) {
    if (savedPosition) return savedPosition
    if (to.path !== from.path) return { top: 0 }
    return undefined
  },
})

router.beforeEach(async (to) => {
  if (!to.meta.auth) return true
  if (!getToken()) return { path: `${ADMIN_ENTRY}/login`, query: { redirect: to.fullPath } }
  if (!user.value) {
    try {
      user.value = await api.me()
    } catch {
      setToken('')
      user.value = null
      return { path: `${ADMIN_ENTRY}/login` }
    }
  }
  return true
})

router.afterEach((to) => {
  const title = to.meta.title as string | undefined
  document.title = title && title !== '首页' ? `${title} · ${settings.value.site_title}` : settings.value.site_title
})

export default router
