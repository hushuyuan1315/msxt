<script setup vapor lang="ts">
import { computed, nextTick, onMounted, onUnmounted, ref, watch } from 'vue'
import { useRoute } from 'vue-router'
import { api, getSnapshot, loadSnapshot, type Comment, type Post } from '@/api'
import { notify, settings } from '@/composables/useSite'
import { clearPostToc, scrollToHeading, setActiveHeading, setPostToc } from '@/composables/usePostToc'
import { renderMarkdown, renderMarkdownPreview, renderMermaidBlocks, type TocItem } from '@/utils/markdown'
import { formatDate, formatNumber, relativeDate } from '@/utils/format'
import { handleCodeCopy } from '@/utils/clipboard'
import { deviceHint } from '@/utils/transfer'
import CommentThread from '@/components/CommentThread.vue'

const PICKER_EMOJIS = [
  '😀', '😄', '😁', '😆', '😅', '🤣', '😊', '😍', '🥰', '😎', '🤔', '🙄',
  '😴', '😭', '😡', '👍', '👏', '❤️', '🎉', '🚀', '🔥', '✨', '👀', '💯',
]

const route = useRoute()
const post = ref<Post | null>(null)
const comments = ref<Comment[]>([])
const myLikedComments = ref<number[]>([])
const html = ref('')
const toc = ref<TocItem[]>([])
const loading = ref(true)
const error = ref('')

const commentForm = ref({ author: '', email: '', website: '', content: '' })
const replyTo = ref<Comment | null>(null)
const sortBy = ref<'latest' | 'hottest'>('latest')
const previewMode = ref(false)
const emojiOpen = ref(false)
const submitting = ref(false)
const zoomUrl = ref('')
const neighbors = ref<{ prev: Post | null; next: Post | null }>({ prev: null, next: null })

const slug = computed(() => String(route.params.slug || ''))
const previewHtml = computed(() => renderMarkdownPreview(commentForm.value.content).html)

const threadList = computed(() => {
  // 所有子回复（含对子回复的回复）平铺到所属根评论下，限制展示为 2 层，避免三级回复被隐藏
  const byId = new Map(comments.value.map((c) => [c.id, c]))
  const rootOf = (c: Comment): number => {
    let cur = c
    const seen = new Set<number>([cur.id])
    while (cur.parent_id) {
      const parent = byId.get(cur.parent_id)
      if (!parent || seen.has(parent.id)) break
      seen.add(parent.id)
      cur = parent
    }
    return cur.id
  }
  const roots = comments.value.filter((c) => !c.parent_id || !byId.has(c.parent_id))
  const repliesOf = (id: number) =>
    comments.value
      .filter((c) => c.parent_id && rootOf(c) === id)
      .sort((a, b) => a.created_at.localeCompare(b.created_at))
  const list = roots.map((c) => ({ comment: c, replies: repliesOf(c.id) }))
  if (sortBy.value === 'hottest') {
    return [...list].sort(
      (a, b) =>
        b.comment.like_count + b.replies.length - (a.comment.like_count + a.replies.length) ||
        b.comment.created_at.localeCompare(a.comment.created_at),
    )
  }
  return [...list].sort((a, b) => b.comment.created_at.localeCompare(a.comment.created_at))
})
const totalComments = computed(() => comments.value.length)

// 评论为准实时数据：绕过静态快照直连 D1，页面停留时自适应轮询，让别人的新评论自动出现
let observer: IntersectionObserver | undefined
let commentsVisible = false
let disposed = false
let postRevision = 0
let commentRevision = 0
let commentsTimer: ReturnType<typeof setTimeout> | null = null
let commentsSig = ''
const commentsSignature = (list: Comment[]) => list.map((c) => `${c.id}:${c.like_count}:${c.status}`).join('|')

function stopCommentsPoll() {
  if (commentsTimer !== null) {
    clearTimeout(commentsTimer)
    commentsTimer = null
  }
}

async function refreshComments(silent = true) {
  try {
    const request = ++commentRevision
    const cm = await api.postComments(slug.value)
    if (disposed || request !== commentRevision) return
    const sig = commentsSignature(cm)
    if (sig !== commentsSig) {
      commentsSig = sig
      comments.value = cm
    }
  } catch (e) {
    if (!silent) notify(e instanceof Error ? e.message : '评论加载失败', 'error')
  }
}

function scheduleCommentsPoll() {
  stopCommentsPoll()
  if (disposed || !commentsVisible || document.hidden || import.meta.env.VITE_STATIC_SNAPSHOT === '1') return
  const writing = !!commentForm.value.content.trim() || emojiOpen.value || submitting.value
  const delay = writing ? 8_000 : 20_000
  commentsTimer = setTimeout(async () => {
    await refreshComments(true)
    scheduleCommentsPoll()
  }, delay)
}

async function loadPost() {
  const request = ++postRevision
  commentRevision++ // 让上一篇文章尚未返回的评论刷新失效，避免串入旧文章评论
  observer?.disconnect()
  observer = undefined
  commentsVisible = false
  loading.value = true
  error.value = ''
  clearPostToc()
  stopCommentsPoll()
  commentsSig = ''
  try {
    const [p, cm] = await Promise.all([api.post(slug.value), api.postComments(slug.value)])
    if (request !== postRevision || disposed) return
    if (!p) throw new Error('文章不存在，或尚未刷新静态快照')
    post.value = p
    comments.value = cm
    commentsSig = commentsSignature(cm)
    const rendered = renderMarkdown(p.content)
    html.value = rendered.html
    toc.value = rendered.toc
    setPostToc(rendered.toc)
    document.title = `${p.title} · ${settings.value.site_title}`

    const snap = getSnapshot() || (await loadSnapshot())
    try {
      myLikedComments.value = JSON.parse(localStorage.getItem('msxt_comment_liked') || '[]')
    } catch {
      myLikedComments.value = []
    }

    // 上一篇 / 下一篇：同源静态快照中按发布时间排序
    const published = (snap?.posts || [])
      .filter((x) => x.status === 'published')
      .sort((a, b) => (b.published_at || b.created_at).localeCompare(a.published_at || a.created_at))
    const idx = published.findIndex((x) => x.slug === p.slug)
    neighbors.value = {
      prev: idx >= 0 ? published[idx + 1] || null : null,
      next: idx > 0 ? published[idx - 1] || null : null,
    }

  } catch (e) {
    if (request !== postRevision || disposed) return
    error.value = e instanceof Error ? e.message : '文章加载失败'
  } finally {
    if (request !== postRevision || disposed) return
    loading.value = false
    await nextTick()
    if (request !== postRevision || disposed) return
    if (post.value && !error.value) {
      renderMermaidBlocks(document.querySelector('.post-content .prose'), document.documentElement.dataset.theme === 'dark')
      const hash = window.location.hash.slice(1)
      const hashTarget = hash && toc.value.find(item => item.id === hash || encodeURIComponent(item.id) === hash)
      if (hashTarget) scrollToHeading(hashTarget.id)
      requestAnimationFrame(scrollSpy)
      const section = document.getElementById('waline')
      if (section && 'IntersectionObserver' in window) {
        const current = new IntersectionObserver(entries => {
          if (disposed || observer !== current) return
          commentsVisible = entries[entries.length - 1]?.isIntersecting ?? false
          scheduleCommentsPoll()
        })
        observer = current
        current.observe(section)
      } else {
        commentsVisible = true
        scheduleCommentsPoll()
      }
    }
  }
}

function likedComment(id: number): boolean {
  return myLikedComments.value.includes(id)
}

async function toggleCommentLike(c: Comment) {
  const had = likedComment(c.id)
  const next = !had
  myLikedComments.value = next
    ? [...myLikedComments.value, c.id]
    : myLikedComments.value.filter((x) => x !== c.id)
  c.like_count = Math.max(0, c.like_count + (next ? 1 : -1))
  localStorage.setItem('msxt_comment_liked', JSON.stringify(myLikedComments.value))
  try {
    const res = await api.likeComment(c.id, next)
    c.like_count = res.like_count
  } catch (e) {
    myLikedComments.value = had ? [...myLikedComments.value, c.id] : myLikedComments.value.filter((x) => x !== c.id)
    c.like_count = Math.max(0, c.like_count + (next ? -1 : 1))
    notify(e instanceof Error ? e.message : '点赞失败', 'error')
  }
}

function replyComment(c: Comment) {
  replyTo.value = c
  commentForm.value.content = `@${c.author}: `
  document.getElementById('vanblog-comment-textarea')?.focus()
}

function insertEmoji(emoji: string) {
  const area = document.getElementById('vanblog-comment-textarea') as HTMLTextAreaElement | null
  if (!area) {
    commentForm.value.content += emoji
    return
  }
  const start = area.selectionStart ?? commentForm.value.content.length
  const end = area.selectionEnd ?? start
  commentForm.value.content = commentForm.value.content.slice(0, start) + emoji + commentForm.value.content.slice(end)
  requestAnimationFrame(() => {
    area.focus()
    area.setSelectionRange(start + emoji.length, start + emoji.length)
  })
  emojiOpen.value = false
}

async function submitComment() {
  const form = commentForm.value
  if (!form.author.trim() || !form.content.trim()) {
    notify('请填写昵称和评论内容', 'error')
    return
  }
  submitting.value = true
  try {
    const created = await api.addComment(slug.value, {
      author: form.author.trim(),
      email: form.email.trim(),
      website: form.website.trim(),
      parent_id: replyTo.value?.id ?? null,
      device: deviceHint(),
      content: form.content.trim(),
    })
    if (created.status === 'approved') {
      await refreshComments(true)
      notify('评论已发布', 'success')
    } else {
      notify('评论已提交，等待博主审核', 'success')
    }
    form.content = ''
    replyTo.value = null
    previewMode.value = false
    scheduleCommentsPoll()
    localStorage.setItem('msxt_comment_author', form.author.trim())
    localStorage.setItem('msxt_comment_email', form.email.trim())
    localStorage.setItem('msxt_comment_website', form.website.trim())
  } catch (e) {
    notify(e instanceof Error ? e.message : '提交失败', 'error')
  } finally {
    submitting.value = false
  }
}

async function onProseClick(event: MouseEvent) {
  const target = event.target as HTMLElement | null
  if (!target) return
  const zoom = target.closest('img[data-zoomable]') as HTMLImageElement | null
  if (zoom) {
    zoomUrl.value = zoom.src
    return
  }
  if (target.closest('.vb-copy-code')) {
    const ok = await handleCodeCopy(target)
    if (!ok) notify('复制失败，请手动选中代码复制', 'error')
  }
}

function scrollSpy() {
  if (!toc.value.length) return
  const nodes = toc.value.map((item) => document.getElementById(item.id)).filter(Boolean) as HTMLElement[]
  let current = toc.value[0].id
  for (const node of nodes) {
    if (node.getBoundingClientRect().top <= 140) current = node.id
  }
  setActiveHeading(current)
}

function backToTop() {
  window.scrollTo({ top: 0, behavior: 'smooth' })
}

function onVisibilityChange() {
  stopCommentsPoll()
  if (document.hidden || !commentsVisible || import.meta.env.VITE_STATIC_SNAPSHOT === '1') return
  void refreshComments(true)
  scheduleCommentsPoll()
}

onMounted(() => {
  commentForm.value.author = localStorage.getItem('msxt_comment_author') || ''
  commentForm.value.email = localStorage.getItem('msxt_comment_email') || ''
  commentForm.value.website = localStorage.getItem('msxt_comment_website') || ''
  loadPost()
  window.addEventListener('scroll', scrollSpy, { passive: true })
  document.addEventListener('visibilitychange', onVisibilityChange)
})
onUnmounted(() => {
  disposed = true
  observer?.disconnect()
  stopCommentsPoll()
  window.removeEventListener('scroll', scrollSpy)
  document.removeEventListener('visibilitychange', onVisibilityChange)
  clearPostToc()
})
watch(slug, loadPost)
</script>

<template>
  <div class="vb-post-page">
    <div v-if="loading" class="vb-card vb-empty">正在加载文章…</div>
    <div v-else-if="error" class="vb-card vb-empty">{{ error }}</div>
    <template v-else-if="post">
      <!-- VanBlog 文章卡片 -->
      <div class="post-card-wrapper" data-post-type="article">
        <div id="post-card" class="post-card">
          <div class="post-card-corner" aria-hidden="true">
            <svg viewBox="0 0 1024 1024" xmlns="http://www.w3.org/2000/svg"><path d="M878.3 392.1L631.9 145.7c-6.5-6.5-15-9.7-23.5-9.7s-17 3.2-23.5 9.7L423.8 306.9c-12.2-1.4-24.5-2-36.8-2-73.2 0-146.4 24.1-206.5 72.3-15.4 12.3-16.7 35.4-2.7 49.4l181.7 181.7-215.4 215.2c-2.6 2.6-4.6 6.1-4.6 9.8l-3.4 37.2c-0.9 9.4 6.6 17.4 15.9 17.4l37.2-3.4c3.7-0.3 7.2-2 9.8-4.6l215.4-215.4 181.7 181.7c12.3 15.4 35.4 16.7 49.4 2.7l215.4-215.4 161.1 161.1c12.8 12.8 33.5 12.8 46.3 0l46.3-46.3c12.8-12.8 12.8-33.5 0-46.3L666.2 549.3l-24.5 24.5-34.4 3.8c-33.7 3.7-67.2 1-99.4-8.2-19-5.4-36.2-14.8-52.2-26.8l-19.3-14.3L262 408.8c12.9-7.1 31.1-15.5 40.3-17.9 27.9-13.1 57.4-19.9 88.1-19.9 9.6 0 19.2 0.5 28.8 1.6l34.4 3.8 24.5-24.5L608.5 224 800 415.5 810.6 404.9c12.8-12.8 12.8-33.5 0-46.3l-46.3-46.3c-12.8-12.8-33.5-12.8-46.3 0L666.2 363.9 631.9 145.7Z"/></svg>
          </div>
          <div class="post-card-title"><h1 class="reader-title">{{ post.title }}</h1></div>
          <div class="post-card-sub-title">
            <span class="inline-flex px-2">{{ settings.author_name }}</span>
            <span class="inline-flex px-2">{{ formatDate(post.published_at || post.created_at) }}</span>
            <span v-if="post.updated_at && post.updated_at.slice(0, 10) !== (post.published_at || post.created_at).slice(0, 10)" class="inline-flex px-2">
              更新于 {{ formatDate(post.updated_at) }}
            </span>
            <RouterLink v-if="post.category_slug" :to="`/blog/category/${post.category_slug}`" class="inline-flex px-2 post-meta-link">
              {{ post.category_name }}
            </RouterLink>
            <span class="inline-flex px-2">{{ formatNumber(post.view_count) }} 次阅读</span>
            <span class="inline-flex px-2">约 {{ post.reading_time }} 分钟</span>
          </div>
          <div v-if="post.cover_url" class="article-cover">
            <img :src="post.cover_url" :alt="post.title" loading="lazy" />
          </div>
          <div class="post-content">
            <div class="prose markdown-body" @click="onProseClick" v-html="html"></div>
          </div>
          <div v-if="post.tags?.length" class="post-tags-line">
            <RouterLink v-for="tag in post.tags" :key="tag" :to="`/blog/tag/${encodeURIComponent(tag)}`" class="vb-tag-chip">
              #{{ tag }}
            </RouterLink>
          </div>
          <nav v-if="neighbors.prev || neighbors.next" class="post-neighbors" aria-label="相邻文章">
            <RouterLink v-if="neighbors.prev" :to="`/blog/post/${neighbors.prev.slug}`" class="neighbor-item">
              <span class="neighbor-dir">上一篇 <span aria-hidden="true">←</span></span>
              <span class="neighbor-title">{{ neighbors.prev.title }}</span>
            </RouterLink>
            <span v-else></span>
            <RouterLink v-if="neighbors.next" :to="`/blog/post/${neighbors.next.slug}`" class="neighbor-item align-right">
              <span class="neighbor-dir">下一篇 <span aria-hidden="true">→</span></span>
              <span class="neighbor-title">{{ neighbors.next.title }}</span>
            </RouterLink>
          </nav>
        </div>
      </div>

      <!-- VanBlog 评论区（实时读取 D1，无登录/注册） -->
      <section id="waline" class="vanblog-comment card-shadow" aria-label="写评论">
        <div class="comment-heading"><h2>写评论</h2></div>
        <form class="comment-form" @submit.prevent="submitComment">
          <div v-if="replyTo" class="comment-target">
            <span>回复 @{{ replyTo.author }}</span>
            <button type="button" @click="replyTo = null; commentForm.content = ''">取消</button>
          </div>
          <div class="comment-profile">
            <label>
              <svg aria-hidden="true" width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M16 8a4 4 0 1 1-8 0 4 4 0 0 1 8 0ZM4 21a8 7 0 0 1 16 0"/></svg>
              <input v-model="commentForm.author" type="text" autocomplete="nickname" aria-label="评论昵称" maxlength="40" placeholder="昵称 *" required />
            </label>
            <label>
              <svg aria-hidden="true" width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M5 5h14q2 0 2 2v10q0 2-2 2H5q-2 0-2-2V7q0-2 2-2ZM3 7l9 6 9-6"/></svg>
              <input v-model="commentForm.email" type="email" autocomplete="email" aria-label="评论邮箱" maxlength="120" placeholder="邮箱（选填）" />
            </label>
            <label>
              <svg aria-hidden="true" width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M10 13a5 5 0 0 0 7.5.5l3-3a5 5 0 0 0-7-7L12 5M14 11a5 5 0 0 0-7.5-.5l-3 3a5 5 0 0 0 7 7L12 19"/></svg>
              <input v-model="commentForm.website" type="url" inputmode="url" autocomplete="url" aria-label="评论网址" maxlength="120" placeholder="网址（选填）" />
            </label>
          </div>
          <textarea
            id="vanblog-comment-textarea"
            v-model="commentForm.content"
            rows="3"
            aria-label="评论内容"
            maxlength="2000"
            placeholder="写下你的想法，支持 Markdown"
            required
          ></textarea>
          <div v-if="previewMode" class="comment-preview markdown-body" v-html="previewHtml"></div>
          <div class="comment-toolbar">
            <div class="comment-emoji">
              <button type="button" aria-label="表情" title="表情" :aria-expanded="emojiOpen" @click="emojiOpen = !emojiOpen">
                <svg aria-hidden="true" width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M22 12a10 10 0 1 1-20 0 10 10 0 0 1 20 0ZM8 14q4 5 8 0M9 9v.5M15 9v.5"/></svg>
                <span>表情</span>
              </button>
              <div v-if="emojiOpen" class="comment-picker">
                <button v-for="e in PICKER_EMOJIS" :key="e" type="button" @click="insertEmoji(e)">{{ e }}</button>
              </div>
            </div>
            <button
              type="button"
              class="comment-preview-toggle"
              :aria-pressed="previewMode"
              :disabled="!commentForm.content.trim()"
              @click="previewMode = !previewMode"
            >
              <svg aria-hidden="true" width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M2 12s3-7 10-7 10 7 10 7-3 7-10 7S2 12 2 12ZM15 12a3 3 0 1 1-6 0 3 3 0 0 1 6 0Z"/></svg>
              <span>{{ previewMode ? '编辑' : '预览' }}</span>
            </button>
            <button type="submit" class="comment-primary" :disabled="submitting">{{ submitting ? '提交中…' : '提交评论' }}</button>
          </div>
        </form>

        <div id="vanblog-comment-list" class="comment-list-heading">
          <h2>{{ totalComments }} 条评论</h2>
          <div class="comment-sort">
            <button type="button" :aria-pressed="sortBy === 'latest'" @click="sortBy = 'latest'">最新</button>
            <button type="button" :aria-pressed="sortBy === 'hottest'" @click="sortBy = 'hottest'">最热</button>
          </div>
        </div>

        <template v-if="threadList.length">
          <CommentThread
            v-for="thread in threadList"
            :key="thread.comment.id"
            :comment="thread.comment"
            :replies="thread.replies"
            :author-name="settings.author_name"
            :liked="likedComment"
            @reply="replyComment"
            @like="toggleCommentLike"
          />
        </template>
        <p v-else class="comment-notice">还没有评论，来抢个沙发吧～</p>
        <button type="button" class="comment-back-top" @click="backToTop">返回顶部</button>
      </section>
    </template>

    <Teleport to="body">
      <div v-if="zoomUrl" class="vb-image-lightbox" @click.self="zoomUrl = ''">
        <button type="button" class="vb-image-lightbox-close" @click="zoomUrl = ''">×</button>
        <img :src="zoomUrl" alt="图片预览" />
      </div>
    </Teleport>
  </div>
</template>
