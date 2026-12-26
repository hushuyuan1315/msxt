<script setup vapor lang="ts">
import { onMounted, ref, watch } from 'vue'
import { api, type SlideResult } from '@/api'

type SlideData = {
  token: string
  background: string
  piece: string
  width: number
  height: number
  piece_size: number
  piece_y?: number
}

const props = defineProps<{ show: boolean; title?: string }>()
const emit = defineEmits<{
  success: [payload: SlideResult]
  close: []
}>()

const challenge = ref<SlideData | null>(null)
const offset = ref(0)
const dragging = ref(false)
const loading = ref(false)
const loadError = ref('')
const trace = ref<[number, number][]>([])
let startX = 0
let startAt = 0

const svgUri = (svg: string) => `data:image/svg+xml;charset=utf-8,${encodeURIComponent(svg)}`

async function load() {
  loading.value = true
  loadError.value = ''
  offset.value = 0
  trace.value = []
  try {
    challenge.value = await api.slide()
  } catch (e) {
    loadError.value = e instanceof Error ? e.message : '加载验证码失败'
  } finally {
    loading.value = false
  }
}

watch(
  () => props.show,
  (visible) => {
    if (visible) load()
  },
)
onMounted(() => {
  if (props.show) load()
})

function onPointerDown(event: PointerEvent) {
  if (!challenge.value || loading.value) return
  dragging.value = true
  startX = event.clientX - offset.value
  startAt = performance.now()
  trace.value = [[0, Math.round(offset.value)]]
  ;(event.currentTarget as HTMLElement).setPointerCapture(event.pointerId)
}

function onPointerMove(event: PointerEvent) {
  if (!dragging.value || !challenge.value) return
  const max = challenge.value.width - challenge.value.piece_size
  const x = Math.max(0, Math.min(max, event.clientX - startX))
  offset.value = Math.round(x)
  trace.value.push([Math.round(performance.now() - startAt), Math.round(x)])
}

function onPointerUp(event: PointerEvent) {
  if (!dragging.value || !challenge.value) return
  dragging.value = false
  const el = event.currentTarget as HTMLElement
  if (el.hasPointerCapture?.(event.pointerId)) el.releasePointerCapture(event.pointerId)
  if (offset.value < 8) {
    load()
    return
  }
  emit('success', {
    token: challenge.value.token,
    offset: offset.value,
    trace: trace.value,
  })
}
</script>

<template>
  <Teleport to="body">
    <div v-if="show" class="slide-mask" @click.self="emit('close')">
      <div class="slide-dialog">
        <div class="slide-head">
          <strong>{{ title || '安全验证' }}</strong>
          <button type="button" class="slide-close" aria-label="关闭" @click="emit('close')">×</button>
        </div>
        <p class="slide-sub">拖动滑块，将拼图碎片移动到缺口位置</p>

        <div v-if="loading" class="slide-loading">正在加载验证图片…</div>
        <div v-else-if="loadError" class="slide-loading">{{ loadError }}</div>
        <template v-else-if="challenge">
          <div
            class="slide-canvas"
            :style="{ width: challenge.width + 'px', height: challenge.height + 'px' }"
          >
            <img class="slide-bg" :src="svgUri(challenge.background)" alt="拼图背景" draggable="false" />
            <img
              class="slide-piece"
              :src="svgUri(challenge.piece)"
              :style="{
                left: offset + 'px',
                top: (challenge.piece_y ?? 0) + 'px',
                width: challenge.piece_size + 'px',
                height: challenge.piece_size + 'px',
              }"
              alt="拼图碎片"
              draggable="false"
            />
            <div v-if="!dragging && offset === 0" class="slide-hint">按住下方滑块开始拖动</div>
          </div>
          <div
            class="slide-track"
            :style="{ width: challenge.width + 'px' }"
            @pointerdown="onPointerDown"
            @pointermove="onPointerMove"
            @pointerup="onPointerUp"
            @pointercancel="onPointerUp"
          >
            <div class="slide-filled" :style="{ width: offset + 44 + 'px' }"></div>
            <div class="slide-thumb" :style="{ transform: `translateX(${offset}px)` }">
              {{ dragging ? '' : '»' }}
            </div>
            <span class="slide-track-text">{{ dragging ? '' : '向右拖动完成拼图' }}</span>
          </div>
        </template>

        <div class="slide-foot">
          <button type="button" class="slide-refresh" @click="load">↻ 换一张</button>
          <span>由服务端签发与校验</span>
        </div>
      </div>
    </div>
  </Teleport>
</template>
