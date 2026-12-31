<script setup vapor lang="ts">
import { ref } from 'vue'
import { api } from '@/api'
import { notify } from '@/composables/useSite'
import { uploadFileSmart } from '@/utils/transfer'

const props = defineProps<{
  modelValue: string
  title?: string
  tip?: string
}>()
const emit = defineEmits<{ 'update:modelValue': [value: string] }>()

const inputRef = ref<HTMLInputElement | null>(null)
const uploading = ref(false)
const dragging = ref(false)

async function uploadFiles(files: FileList | File[]) {
  const file = Array.from(files)[0]
  if (!file) return
  if (!file.type.startsWith('image/')) {
    notify('请选择图片文件', 'error')
    return
  }
  uploading.value = true
  try {
    const res = await uploadFileSmart(file, { priority: 'normal' })
    emit('update:modelValue', res.url)
    notify(res.instant ? '秒传命中' : '上传成功', 'success')
  } catch (e) {
    notify(e instanceof Error ? e.message : '上传失败', 'error')
  } finally {
    uploading.value = false
    if (inputRef.value) inputRef.value.value = ''
  }
}

function onSelect(event: Event) {
  const input = event.target as HTMLInputElement
  if (input.files?.length) uploadFiles(input.files)
}

function onDrop(event: DragEvent) {
  dragging.value = false
  if (event.dataTransfer?.files?.length) uploadFiles(event.dataTransfer.files)
}

async function removeImage() {
  const old = props.modelValue
  emit('update:modelValue', '')
  // 与 Element Upload 的 on-remove 一致：同步删除刚上传的本地文件
  if (old.startsWith('/uploads/')) {
    try {
      await api.deleteMedia(old.slice('/uploads/'.length))
    } catch {
      // 文件可能已被媒体库删除，忽略
    }
  }
}
</script>

<template>
  <div class="iu-wrap">
    <div class="iu-label">{{ title || '图片' }}</div>
    <div v-if="modelValue" class="iu-preview">
      <img :src="modelValue" alt="已上传图片" />
      <div class="iu-mask">
        <button type="button" class="iu-mask-btn" @click="inputRef?.click()">更换</button>
        <button type="button" class="iu-mask-btn iu-mask-del" @click="removeImage">删除</button>
      </div>
      <button type="button" class="iu-del" title="删除图片" @click.stop="removeImage">×</button>
    </div>
    <div
      v-else
      class="iu-drop"
      :class="{ 'iu-drop-active': dragging }"
      @click="inputRef?.click()"
      @dragover.prevent="dragging = true"
      @dragleave.prevent="dragging = false"
      @drop.prevent="onDrop"
    >
      <span class="iu-plus">＋</span>
      <span class="iu-text">{{ uploading ? '上传中…' : '点击上传或将图片拖到此处' }}</span>
      <span v-if="tip" class="iu-tip">{{ tip }}</span>
    </div>
    <input
      ref="inputRef"
      type="file"
      accept="image/png,image/jpeg,image/gif,image/webp,image/avif"
      hidden
      @change="onSelect"
    />
  </div>
</template>
