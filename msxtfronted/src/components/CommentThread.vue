<script setup vapor lang="ts">
import { computed } from 'vue'
import type { Comment } from '@/api'
import { renderMarkdownPreview } from '@/utils/markdown'
import { relativeDate } from '@/utils/format'

const props = defineProps<{
  comment: Comment
  replies: Comment[]
  authorName: string
  liked: (id: number) => boolean
}>()
const emit = defineEmits<{ reply: [comment: Comment]; like: [comment: Comment] }>()

const bodyHtml = computed(() => renderMarkdownPreview(props.comment.content).html)
const isAuthor = computed(() => props.comment.author === props.authorName)
</script>

<template>
  <article class="comment-thread">
    <div class="comment-message">
      <div class="comment-avatar" aria-hidden="true">{{ comment.author.slice(0, 1).toUpperCase() }}</div>
      <div class="comment-byline">
        <a v-if="comment.website" :href="comment.website" target="_blank" rel="noopener noreferrer nofollow">{{ comment.author }}</a>
        <strong v-else>{{ comment.author }}</strong>
        <span v-if="isAuthor" class="comment-badge">博主</span>
      </div>
      <div class="comment-text markdown-body" v-html="bodyHtml"></div>
      <div class="comment-meta">
        <span>{{ relativeDate(comment.created_at) }}</span>
        <span v-if="comment.device" class="comment-device">{{ comment.device }}</span>
        <button
          type="button"
          class="comment-like"
          :class="{ active: liked(comment.id) }"
          :aria-pressed="liked(comment.id)"
          @click="emit('like', comment)"
        >
          <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
            <path d="M20.8 4.6a5.5 5.5 0 0 0-7.8 0L12 5.7l-1-1.1a5.5 5.5 0 0 0-7.8 7.8l1 1.1L12 21.2l7.8-7.7 1-1.1a5.5 5.5 0 0 0 0-7.8Z" />
          </svg>
          <span>{{ comment.like_count || '' }}</span>
        </button>
        <button type="button" @click="emit('reply', comment)">回复</button>
      </div>
      <div v-if="replies.length" class="comment-replies">
        <div v-for="child in replies" :key="child.id" class="comment-message">
          <div class="comment-avatar" aria-hidden="true">{{ child.author.slice(0, 1).toUpperCase() }}</div>
          <div class="comment-byline">
            <a v-if="child.website" :href="child.website" target="_blank" rel="noopener noreferrer nofollow">{{ child.author }}</a>
            <strong v-else>{{ child.author }}</strong>
            <span v-if="child.author === authorName" class="comment-badge">博主</span>
          </div>
          <div class="comment-text markdown-body" v-html="renderMarkdownPreview(child.content).html"></div>
          <div class="comment-meta">
            <span>{{ relativeDate(child.created_at) }}</span>
            <span v-if="child.device" class="comment-device">{{ child.device }}</span>
            <button type="button" class="comment-like" @click="emit('like', child)">
              <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
                <path d="M20.8 4.6a5.5 5.5 0 0 0-7.8 0L12 5.7l-1-1.1a5.5 5.5 0 0 0-7.8 7.8l1 1.1L12 21.2l7.8-7.7 1-1.1a5.5 5.5 0 0 0 0-7.8Z" />
              </svg>
              <span>{{ child.like_count || '' }}</span>
            </button>
            <button type="button" @click="emit('reply', child)">回复</button>
          </div>
        </div>
      </div>
    </div>
  </article>
</template>
