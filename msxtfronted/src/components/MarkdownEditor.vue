<script setup vapor lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { defaultKeymap, history, historyKeymap, redo, undo } from '@codemirror/commands'
import { markdown as cmMarkdown } from '@codemirror/lang-markdown'
import { languages } from '@codemirror/language-data'
import { defaultHighlightStyle, syntaxHighlighting } from '@codemirror/language'
import { EditorState, type TransactionSpec } from '@codemirror/state'
import { EditorView, keymap, lineNumbers, placeholder as cmPlaceholder } from '@codemirror/view'
import { Editor as TiptapEditor } from '@tiptap/core'
import StarterKit from '@tiptap/starter-kit'
import ImageExtension from '@tiptap/extension-image'
import LinkExtension from '@tiptap/extension-link'
import PlaceholderExtension from '@tiptap/extension-placeholder'
import { Table as TableExtension, TableCell, TableHeader, TableRow } from '@tiptap/extension-table'
import TaskItem from '@tiptap/extension-task-item'
import TaskList from '@tiptap/extension-task-list'
import { marked } from 'marked'
import {
  calloutMarkdown,
  markdownToTiptapHtml,
  renderMarkdownPreview,
  renderMermaidBlocks,
  tiptapHtmlToMarkdown,
  type CalloutKind,
} from '@/utils/markdownCodec'
import { icon } from '@/utils/editorIcons'
import { handleCodeCopy } from '@/utils/clipboard'
import { notify } from '@/composables/useSite'
import 'katex/dist/katex.min.css'

type Mode = 'source' | 'rich'
type Layout = 'editor' | 'split' | 'preview'
type FormatAction =
  | 'bold' | 'italic' | 'strike' | 'code' | 'heading' | 'bullet' | 'ordered'
  | 'quote' | 'link' | 'fence' | 'more' | 'undo' | 'redo' | 'table'

const props = defineProps<{
  modelValue: string
  status?: string
  uploading?: boolean
  upload: (file: File) => Promise<string>
}>()
const emit = defineEmits<{
  'update:modelValue': [value: string]
  save: []
}>()

const mode = ref<Mode>('source')
const layout = ref<Layout>('split')
const focusMode = ref(false)
const softBreak = ref(localStorage.getItem('vanblog_editor_soft_break') === 'true')
const outlineOpen = ref(false)
const emojiOpen = ref(false)
const calloutOpen = ref(false)
const calloutTitle = ref('')
const syncScroll = ref(localStorage.getItem('vanblog_editor_sync_scroll') !== 'false')
const slashOpen = ref(false)
const lineNumber = ref(1)
const isUploading = ref(false)

const cmHost = ref<HTMLElement | null>(null)
const richHost = ref<HTMLElement | null>(null)
const previewRef = ref<HTMLElement | null>(null)
const fileInput = ref<HTMLInputElement | null>(null)

let cmView: EditorView | null = null
let tiptap: TiptapEditor | null = null
let ignoreScrollUntil = 0
let previewAnchors: Array<{ line: number; el: HTMLElement }> = []

const preview = computed(() => renderMarkdownPreview(props.modelValue, { withLineAnchors: true }))
const previewHtml = computed(() => preview.value.html)
const calloutKinds: { kind: CalloutKind; label: string; icon: string }[] = [
  { kind: 'info', label: '相关信息', icon: 'info' },
  { kind: 'note', label: '注', icon: 'note' },
  { kind: 'tip', label: '提示', icon: 'tip' },
  { kind: 'warning', label: '注意', icon: 'warning' },
  { kind: 'danger', label: '警告', icon: 'danger' },
]
const emojis = [
  '😀','😃','😄','😁','😆','😅','😂','🤣',
  '😊','😇','🙂','😉','😍','🥰','😘','😋',
  '🤔','🤨','😐','😑','😏','😎','🤩','🥳',
  '😭','😤','😡','🤯','😱','🥺','😴','🤤',
  '👍','👎','👏','🙌','🙏','🤝','💪','✌️',
  '❤️','🧡','💛','💚','💙','💜','✨','🎉',
  '🔥','🌟','🚀','💡','📝','📌','✅','❌',
]
const outline = computed(() => {
  const items: { pos: number; level: number; title: string }[] = []
  let cursor = 0
  const src = (props.modelValue || '').replace(/\r\n?/g, '\n')
  for (const token of marked.lexer(src)) {
    const pos = src.indexOf(token.raw, cursor)
    if (pos === -1) continue
    cursor = pos + token.raw.length
    if (token.type === 'heading') {
      items.push({ pos, level: token.depth, title: token.text })
    }
  }
  return items
})
const wordCount = computed(() => {
  const text = (props.modelValue || '')
    .replace(/```[\s\S]*?```/g, '')
    .replace(/[#*`>~\[\]()!|_-]/g, '')
  const cjk = (text.match(/[\u4e00-\u9fff]/g) || []).length
  const words = (text.replace(/[\u4e00-\u9fff]/g, ' ').match(/[A-Za-z0-9_]+/g) || []).length
  return cjk + words
})
const showPreview = computed(() => mode.value === 'source' && (layout.value === 'split' || layout.value === 'preview'))

function closeMenus() {
  outlineOpen.value = false
  emojiOpen.value = false
  calloutOpen.value = false
  slashOpen.value = false
}

/* ---------------- CodeMirror 6 源码模式 ---------------- */
function formatMarkdown(state: EditorState, action: FormatAction): TransactionSpec | null {
  const { from, to } = state.selection.main
  const { doc } = state
  const selected = doc.sliceString(from, to)
  const change = (start: number, end: number, insert: string, anchor: number, head = anchor): TransactionSpec => ({
    changes: { from: start, to: end, insert },
    selection: { anchor, head },
    scrollIntoView: true,
  })
  const marks: Record<string, string> = { bold: '**', italic: '*', strike: '~~', code: '`' }
  const prefixes: Record<string, string> = { heading: '## ', bullet: '- ', ordered: '1. ', quote: '> ' }

  if (action in marks) {
    const mark = marks[action]
    const n = mark.length
    const wrapped = from >= n && doc.sliceString(from - n, from) === mark && doc.sliceString(to, to + n) === mark
    if (wrapped) return change(from - n, to + n, selected, from - n, to - n)
    if (selected.length >= 2 * n && selected.startsWith(mark) && selected.endsWith(mark)) {
      return change(from, to, selected.slice(n, -n), from, to - 2 * n)
    }
    return change(from, to, mark + selected + mark, from + n, to + n)
  }
  if (action === 'link') {
    const url = /^https?:\/\/[^\s]+$/.test(selected)
    const insert = url ? `[](${selected})` : `[${selected}](https://)`
    return url || !selected ? change(from, to, insert, from + 1) : change(from, to, insert, to + 3, from + insert.length - 1)
  }
  if (action === 'more') {
    const original = doc.toString()
    const old = findDivider(original)
    if (old && to >= old.from && to <= old.to) return { selection: { anchor: old.from, head: old.to }, scrollIntoView: true }
    const before = original.slice(0, to)
    const after = original.slice(to)
    const leading = !before || before.endsWith('\n\n') ? '' : before.endsWith('\n') ? '\n' : '\n\n'
    const trailing = after.startsWith('\n\n') ? '' : after.startsWith('\n') ? '\n' : '\n\n'
    const insert = leading + '<!-- more -->' + trailing
    let cursor = to + insert.length + (2 - trailing.length)
    const changes = [{ from: to, to, insert }]
    if (old) {
      const standalone = old.from === 0 || original[old.from - 1] === '\n'
      const next = standalone ? original.slice(old.to).match(/^\n{0,2}/)?.[0] || '' : ''
      const end = Math.min(old.to + next.length, old.to <= to ? to : doc.length)
      changes.push({ from: old.from, to: end, insert: '' })
      if (old.from < to) cursor -= end - old.from
    }
    return { changes, selection: { anchor: cursor }, scrollIntoView: true }
  }
  const start = doc.lineAt(from).from
  const end = doc.lineAt(to > from && doc.lineAt(to).from === to ? to - 1 : to).to
  const lines = doc.sliceString(start, end).split('\n')
  if (action === 'fence') {
    const line = lines.join('\n')
    const fence = line.includes('```') ? '~~~~' : '```'
    const offset = start + fence.length + 1
    return change(start, end, fence + '\n' + line + '\n' + fence, offset, offset + line.length)
  }
  const prefix = prefixes[action]
  const pattern = action === 'ordered' ? /^\d+\. / : new RegExp('^' + prefix)
  const remove = lines.every((line) => pattern.test(line))
  const insert = lines
    .map((line, i) => {
      if (remove) return line.replace(pattern, '')
      if (action === 'heading') return prefix + line.replace(/^#{1,6}\s+/, '')
      return (action === 'ordered' ? `${i + 1}. ` : prefix) + line
    })
    .join('\n')
  const delta = insert.length - (end - start)
  return from === to
    ? change(start, end, insert, Math.max(start, from + delta))
    : change(start, end, insert, start, start + insert.length)
}

function findDivider(markdown: string) {
  const regex = /<!--\s*more\s*-->/gi
  let m: RegExpExecArray | null
  while ((m = regex.exec(markdown))) {
    const lineStart = markdown.lastIndexOf('\n', m.index) + 1
    const before = markdown.slice(lineStart, m.index).trim()
    const lineEnd = markdown.indexOf('\n', m.index + m[0].length)
    const after = markdown.slice(m.index + m[0].length, lineEnd === -1 ? markdown.length : lineEnd).trim()
    if (!before && !after) return { from: m.index, to: m.index + m[0].length }
  }
  return null
}

function insertSnippet(snippet: string, selectOffset?: number, keepScroll = false) {
  if (mode.value === 'rich' && tiptap) {
    tiptap.chain().focus().insertContent(snippet).run()
    return
  }
  if (mode.value !== 'source' || !cmView) return
  const view = cmView
  const pos = view.state.selection.main.head
  const scroller = view.scrollDOM
  const prevTop = scroller.scrollTop
  view.dispatch({
    changes: { from: pos, to: pos, insert: snippet },
    selection: { anchor: pos + (selectOffset ?? snippet.length) },
    scrollIntoView: !keepScroll,
  })
  if (keepScroll) {
    scroller.scrollTop = prevTop
    view.contentDOM.focus({ preventScroll: true })
  } else {
    view.focus()
  }
}

function insertCallout(kind: CalloutKind, title: string) {
  if (mode.value !== 'source' || !cmView) return
  const view = cmView
  const { from, to } = view.state.selection.main
  const selected = view.state.sliceDoc(from, to)
  const placeholderText = '在这里输入提示内容'
  const body = selected || placeholderText
  const insert = '\n\n' + calloutMarkdown(kind, title, body) + '\n\n'
  const anchor = from + insert.indexOf('\n') + 1 + (kind.length + (title ? title.length + 11 : 0)) + 2
  view.dispatch({
    changes: { from, to, insert },
    selection: { anchor: Math.min(anchor, from + insert.length), head: Math.min(anchor + body.length, from + insert.length) },
    scrollIntoView: true,
  })
  view.focus()
  calloutTitle.value = ''
  calloutOpen.value = false
}

function isImageFile(file: File): boolean {
  return file.type.startsWith('image/') || /\.(png|jpe?g|gif|webp|avif|svg)$/i.test(file.name)
}

function escapeHtmlAttr(value: string): string {
  return value.replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' })[c] || c)
}

async function uploadAndInsert(file: File) {
  isUploading.value = true
  try {
    const url = await props.upload(file)
    const alt = file.name.replace(/\.[^.]+$/, '') || 'file'
    if (mode.value === 'rich' && tiptap) {
      const safeUrl = escapeHtmlAttr(url)
      const html = isImageFile(file)
        ? `<img src="${safeUrl}" alt="${escapeHtmlAttr(alt)}" />`
        : `<a href="${safeUrl}">${escapeHtmlAttr(file.name)}</a>`
      tiptap.chain().focus().insertContent(html).run()
      return
    }
    const mdUrl = url.replace(/ /g, '%20').replace(/\)/g, '%29')
    insertSnippet(isImageFile(file) ? `![${alt}](${mdUrl})` : `[${file.name}](${mdUrl})`, undefined, true)
  } catch (e) {
    notify(e instanceof Error ? e.message : '文件上传失败', 'error')
  } finally {
    isUploading.value = false
    if (fileInput.value) fileInput.value.value = ''
  }
}

function createSourceEditor(initial: string) {
  cmView?.destroy()
  if (!cmHost.value) return
  const view = new EditorView({
    state: EditorState.create({
      doc: initial,
      extensions: [
        lineNumbers(),
        history(),
        cmMarkdown({ codeLanguages: languages }),
        syntaxHighlighting(defaultHighlightStyle, { fallback: true }),
        cmPlaceholder('## 从这里开始写作…\n\n支持 Markdown、KaTeX 数学公式（$...$ / $$...$$）、Mermaid 图表、Callout 提示块；可直接把图片拖进来上传。'),
        keymap.of([
          {
            key: 'Mod-b', run: () => { runFormat('bold'); return true },
          },
          {
            key: 'Mod-i', run: () => { runFormat('italic'); return true },
          },
          {
            key: 'Mod-k', run: () => { runFormat('link'); return true },
          },
          {
            key: 'Mod-s', run: () => { emit('save'); return true },
          },
          ...defaultKeymap,
          ...historyKeymap,
        ]),
        EditorView.updateListener.of((update) => {
          if (update.docChanged) emit('update:modelValue', update.state.doc.toString())
          if (update.docChanged || update.selectionSet) {
            lineNumber.value = update.state.doc.lineAt(update.state.selection.main.head).number
          }
        }),
        EditorView.domEventHandlers({
          paste(event) {
            const items = event.clipboardData?.items
            if (!items) return false
            for (const item of Array.from(items)) {
              if (item.kind === 'file') {
                const file = item.getAsFile()
                if (file) { event.preventDefault(); void uploadAndInsert(file); return true }
              }
            }
            return false
          },
          drop(event) {
            const files = event.dataTransfer?.files
            if (!files) return false
            for (const file of Array.from(files)) {
              event.preventDefault(); void uploadAndInsert(file); return true
            }
            return false
          },
          scroll() {
            syncPreviewFromSource()
            return false
          },
        }),
      ],
    }),
    parent: cmHost.value,
  })
  cmView = view
}

function destroySourceEditor() {
  cmView?.destroy()
  cmView = null
}

/* ---------------- TipTap 富文本模式 ---------------- */
function createRichEditor(initialMd: string) {
  tiptap?.destroy()
  if (!richHost.value) return
  tiptap = new TiptapEditor({
    element: richHost.value,
    extensions: [
      StarterKit,
      ImageExtension,
      LinkExtension.configure({ openOnClick: false }),
      PlaceholderExtension.configure({ placeholder: '开始写作…' }),
      TableExtension.configure({ resizable: false }),
      TableRow, TableHeader, TableCell,
      TaskList, TaskItem.configure({ nested: true }),
    ],
    content: markdownToTiptapHtml(initialMd),
    editorProps: {
      handlePaste: (_view, event) => {
        for (const item of Array.from(event.clipboardData?.items || [])) {
          if (item.kind === 'file') {
            const file = item.getAsFile()
            if (file) { event.preventDefault(); void uploadAndInsert(file); return true }
          }
        }
        return false
      },
      handleDrop: (_view, event, _slice, moved) => {
        if (moved) return false
        const file = event.dataTransfer?.files?.[0]
        if (file) { event.preventDefault(); void uploadAndInsert(file); return true }
        return false
      },
    },
    onUpdate: ({ editor }) => emit('update:modelValue', tiptapHtmlToMarkdown(editor.getHTML())),
  })
}

function switchMode(next: Mode) {
  if (next === mode.value) return
  closeMenus()
  if (next === 'rich') {
    const md = cmView ? cmView.state.doc.toString() : props.modelValue
    destroySourceEditor()
    mode.value = 'rich'
    nextTick(() => createRichEditor(md))
  } else {
    const md = tiptap ? tiptapHtmlToMarkdown(tiptap.getHTML()) : props.modelValue
    tiptap?.destroy()
    tiptap = null
    mode.value = 'source'
    nextTick(() => createSourceEditor(md))
  }
}

function runFormat(action: FormatAction) {
  if (action === 'undo' || action === 'redo') {
    if (cmView) (action === 'undo' ? undo : redo)(cmView)
    return
  }
  if (mode.value === 'rich' && tiptap) {
    const chain = tiptap.chain().focus()
    const map: Partial<Record<FormatAction, () => void>> = {
      bold: () => chain.toggleBold().run(),
      italic: () => chain.toggleItalic().run(),
      strike: () => chain.toggleStrike().run(),
      code: () => chain.toggleCode().run(),
      heading: () => chain.toggleHeading({ level: 2 }).run(),
      bullet: () => chain.toggleBulletList().run(),
      ordered: () => chain.toggleOrderedList().run(),
      quote: () => chain.toggleBlockquote().run(),
      link: () => {
        const prev = tiptap!.getAttributes('link').href
        const url = window.prompt('输入链接地址', prev || 'https://')
        if (url === null) return
        if (!url) chain.unsetLink().run()
        else chain.setLink({ href: url }).run()
      },
      fence: () => chain.toggleCodeBlock().run(),
      table: () => chain.insertTable({ rows: 3, cols: 3, withHeaderRow: true }).run(),
    }
    map[action]?.()
    return
  }
  if (!cmView) return
  if (action === 'table') {
    insertSnippet('\n| 列 1 | 列 2 | 列 3 |\n| --- | --- | --- |\n| 内容 | 内容 | 内容 |\n')
    return
  }
  const spec = formatMarkdown(cmView.state, action)
  if (spec) {
    cmView.dispatch({ ...spec, userEvent: 'input.format' })
    cmView.focus()
  }
}

function toggleSoftBreak() {
  softBreak.value = !softBreak.value
  localStorage.setItem('vanblog_editor_soft_break', String(softBreak.value))
}

function jumpToOutline(pos: number, index: number) {
  outlineOpen.value = false
  if (mode.value === 'source' && cmView) {
    cmView.dispatch({ selection: { anchor: Math.min(pos, cmView.state.doc.length) }, scrollIntoView: true })
    cmView.focus()
  } else {
    const headings = previewRef.value?.querySelectorAll('h1,h2,h3,h4,h5,h6')
    headings?.[index]?.scrollIntoView({ behavior: 'smooth' })
  }
}

function onPreviewClick(event: MouseEvent) {
  void handleCodeCopy(event.target)
}

function toggleSyncScroll() {
  syncScroll.value = !syncScroll.value
  localStorage.setItem('vanblog_editor_sync_scroll', String(syncScroll.value))
  if (syncScroll.value) syncPreviewFromSource()
}

function elementTop(root: HTMLElement, el: HTMLElement): number {
  return el.getBoundingClientRect().top - root.getBoundingClientRect().top + root.scrollTop
}

function refreshPreviewAnchors() {
  const root = previewRef.value
  const lines = preview.value.lineAnchors
  if (!root || !lines) { previewAnchors = []; return }
  const children = Array.from(root.children) as HTMLElement[]
  const total = Math.min(children.length, lines.length)
  for (let i = 0; i < total; i++) children[i].dataset.srcLine = String(lines[i])
  const headings = Array.from(root.querySelectorAll('h1,h2,h3,h4,h5,h6')) as HTMLElement[]
  const items = outline.value
  const src = (props.modelValue || '').replace(/\r\n?/g, '\n')
  for (let i = 0; i < Math.min(headings.length, items.length); i++) {
    headings[i].dataset.srcLine = String(src.slice(0, items[i].pos).split('\n').length)
  }
  previewAnchors = Array.from(root.querySelectorAll<HTMLElement>('[data-src-line]'))
    .map((el) => ({ line: Number(el.dataset.srcLine) || 1, el }))
    .sort((a, b) => a.line - b.line || elementTop(root, a.el) - elementTop(root, b.el))
}

function syncPreviewFromSource() {
  if (!syncScroll.value || performance.now() < ignoreScrollUntil || !showPreview.value || !previewRef.value || !cmView) return
  const root = previewRef.value
  const scroller = cmView.scrollDOM
  const line = cmView.state.doc.lineAt(cmView.lineBlockAtHeight(scroller.scrollTop).from).number
  let prev = previewAnchors[0]
  let next: (typeof previewAnchors)[number] | undefined
  for (const a of previewAnchors) {
    if (a.line <= line) prev = a
    else { next = a; break }
  }
  if (!prev) return
  let top = elementTop(root, prev.el)
  if (next && next.line > prev.line) {
    const nextTop = elementTop(root, next.el)
    // 相邻块高度悬殊（中间夹大图）时直接对齐起点，避免插值造成跳屏
    if (nextTop - top <= 600) {
      const ratio = Math.min(1, Math.max(0, (line - prev.line) / (next.line - prev.line)))
      top += (nextTop - top) * ratio
    }
  }
  ignoreScrollUntil = performance.now() + 90
  root.scrollTop = Math.max(0, top - 8)
}

function syncSourceFromPreview() {
  if (!syncScroll.value || performance.now() < ignoreScrollUntil || mode.value !== 'source' || !cmView || !previewRef.value) return
  const root = previewRef.value
  let picked = previewAnchors[0]
  for (const a of previewAnchors) {
    if (elementTop(root, a.el) <= root.scrollTop + 24) picked = a
    else break
  }
  if (!picked) return
  const lineNo = Math.min(picked.line, cmView.state.doc.lines)
  const block = cmView.lineBlockAt(cmView.state.doc.line(lineNo).from)
  ignoreScrollUntil = performance.now() + 90
  cmView.scrollDOM.scrollTop = Math.max(0, block.top)
}

function onPreviewScroll() {
  syncSourceFromPreview()
}

async function uploadClipboard() {
  try {
    const items = await navigator.clipboard.read()
    for (const item of items) {
      const type = item.types.find((t) => t.startsWith('image/'))
      if (type) {
        const blob = await item.getType(type)
        await uploadAndInsert(new File([blob], `clipboard-${Date.now()}.png`, { type }))
        return
      }
    }
    alert('剪贴板中没有图片')
  } catch {
    alert('读取剪贴板失败，请使用「插入图片」按钮上传')
  }
}

const slashItems = [
  { label: '标题', icon: 'heading', action: () => runFormat('heading') },
  { label: '粗体', icon: 'bold', action: () => runFormat('bold') },
  { label: '代码块', icon: 'fence', action: () => runFormat('fence') },
  { label: '表格', icon: 'table', action: () => runFormat('table') },
  { label: '提示块', icon: 'tip', action: () => insertCallout('tip', '提示') },
  { label: '数学公式', icon: 'fence', action: () => insertSnippet('\n$$\nE = mc^2\n$$\n') },
  { label: 'Mermaid 图表', icon: 'split', action: () => insertSnippet('\n```mermaid\ngraph TD\n  A[开始] --> B[结束]\n```\n') },
  { label: '摘要截断线', icon: 'more', action: () => runFormat('more') },
]

watch(() => props.modelValue, (value) => {
  if (mode.value === 'source' && cmView && value !== cmView.state.doc.toString()) {
    cmView.dispatch({ changes: { from: 0, to: cmView.state.doc.length, insert: value } })
  }
})

function renderPreviewExtras() {
  nextTick(() => {
    refreshPreviewAnchors()
    renderMermaidBlocks(previewRef.value, document.documentElement.classList.contains('dark'))
  })
}

watch(previewHtml, renderPreviewExtras)
watch(showPreview, (visible) => { if (visible) renderPreviewExtras() })

onMounted(() => {
  createSourceEditor(props.modelValue)
  renderPreviewExtras()
})

onBeforeUnmount(() => {
  cmView?.destroy()
  tiptap?.destroy()
})
</script>

<template>
  <div class="vb-writing" :class="{ 'vb-focus': focusMode }" @mousedown="closeMenus">
    <div class="vb-toolbar">
      <div class="vb-mode">
        <button type="button" :class="{ active: mode === 'source' && layout !== 'preview' }" @click="switchMode('source')">
          <span v-html="icon('source')" /> 源码
        </button>
        <button type="button" :class="{ active: mode === 'rich' }" @click="switchMode('rich')">
          <span v-html="icon('rich')" /> 富文本
        </button>
      </div>

      <div v-if="!(mode === 'source' && layout === 'preview')" class="vb-format-tools" @mousedown.stop>
        <button type="button" title="插入图片" :disabled="isUploading" @click="fileInput?.click()">
          <span v-html="icon('image')" />
        </button>
        <button type="button" class="vb-quick-tool" title="粘贴剪贴板图片" @click="uploadClipboard">
          <span v-html="icon('clipboard')" /><span>粘贴图片</span>
        </button>
        <button type="button" class="vb-quick-tool vb-more-tool" title="插入摘要截断线" @click="runFormat('more')">
          <span v-html="icon('more')" /><span>more</span>
        </button>
        <div class="vb-dropdown-wrap">
          <button type="button" title="插入提示块 Callout" @click.stop="calloutOpen = !calloutOpen; emojiOpen = false; slashOpen = false">
            <span v-html="icon('tip')" />
          </button>
          <div v-if="calloutOpen" class="vb-dropdown-menu vb-callout-menu" @mousedown.stop>
            <input
              v-model="calloutTitle"
              class="vb-callout-title"
              placeholder="自定义标题（可选）"
              @keydown.enter.prevent="insertCallout(calloutKinds[0].kind, calloutTitle.trim() || calloutKinds[0].label)"
            />
            <button
              v-for="c in calloutKinds"
              :key="c.kind"
              type="button"
              @click="insertCallout(c.kind, calloutTitle.trim() || c.label)"
            >
              <span v-html="icon(c.icon)" /> <span class="vb-callout-label">{{ c.label }}</span>
              <code class="vb-callout-code">:::{{ c.kind }}</code>
            </button>
          </div>
        </div>
        <div class="vb-dropdown-wrap">
          <button type="button" title="插入模板 / 命令" @click.stop="slashOpen = !slashOpen; emojiOpen = false; calloutOpen = false">
            <span v-html="icon('slash')" />
          </button>
          <div v-if="slashOpen" class="vb-dropdown-menu" @mousedown.stop>
            <button v-for="item in slashItems" :key="item.label" type="button" @click="item.action(); slashOpen = false">
              <span v-html="icon(item.icon)" /> {{ item.label }}
            </button>
          </div>
        </div>
        <div class="vb-dropdown-wrap">
          <button type="button" title="插入 Emoji" @click.stop="emojiOpen = !emojiOpen; calloutOpen = false; slashOpen = false">
            <span v-html="icon('smile')" />
          </button>
          <div v-if="emojiOpen" class="vb-dropdown-menu vb-emoji-menu" @mousedown.stop>
            <button v-for="e in emojis" :key="e" type="button" class="vb-emoji-item" @click="insertSnippet(e); emojiOpen = false">{{ e }}</button>
          </div>
        </div>

        <span class="vb-tool-sep" />
        <button type="button" title="撤销 (Ctrl+Z)" @click="runFormat('undo')"><span v-html="icon('undo')" /></button>
        <button type="button" title="重做 (Ctrl+Shift+Z)" @click="runFormat('redo')"><span v-html="icon('redo')" /></button>
        <span class="vb-tool-sep" />
        <button type="button" title="标题" @click="runFormat('heading')"><span v-html="icon('heading')" /></button>
        <button type="button" title="粗体 (Ctrl+B)" @click="runFormat('bold')"><span v-html="icon('bold')" /></button>
        <button type="button" title="斜体 (Ctrl+I)" @click="runFormat('italic')"><span v-html="icon('italic')" /></button>
        <button type="button" title="删除线" @click="runFormat('strike')"><span v-html="icon('strike')" /></button>
        <button type="button" title="链接 (Ctrl+K)" @click="runFormat('link')"><span v-html="icon('link')" /></button>
        <span class="vb-tool-sep" />
        <button type="button" title="无序列表" @click="runFormat('bullet')"><span v-html="icon('bullet')" /></button>
        <button type="button" title="有序列表" @click="runFormat('ordered')"><span v-html="icon('ordered')" /></button>
        <button type="button" title="引用" @click="runFormat('quote')"><span v-html="icon('quote')" /></button>
        <button type="button" title="行内代码" @click="runFormat('code')"><span v-html="icon('code')" /></button>
        <button type="button" title="代码块 / 公式" @click="runFormat('fence')"><span v-html="icon('fence')" /></button>
        <button type="button" title="表格" @click="runFormat('table')"><span v-html="icon('table')" /></button>
        <span class="vb-tool-sep" />
        <button type="button" :class="{ active: softBreak }" title="软换行（回车补双空格）" @click="toggleSoftBreak">
          <span v-html="icon('wrap')" />
        </button>
      </div>

      <input
        ref="fileInput"
        type="file"
        accept="image/*,video/*,audio/*,.pdf,.zip,.doc,.docx,.xls,.xlsx,.ppt,.pptx,.txt,.json,.md"
        hidden
        @change="(e) => { const f = (e.target as HTMLInputElement).files?.[0]; if (f) uploadAndInsert(f); (e.target as HTMLInputElement).value = '' }"
      />

      <div class="vb-views">
        <template v-if="mode === 'source'">
          <button type="button" title="纯源码" :class="{ active: layout === 'editor' }" @click="layout = 'editor'">
            <span v-html="icon('editorOnly')" />
          </button>
          <button type="button" title="分栏预览" :class="{ active: layout === 'split' }" @click="layout = 'split'">
            <span v-html="icon('split')" />
          </button>
          <button type="button" title="纯预览" :class="{ active: layout === 'preview' }" @click="layout = 'preview'">
            <span v-html="icon('eye')" />
          </button>
        </template>
        <button type="button" :title="focusMode ? '退出专注' : '专注模式'" :class="{ active: focusMode }" @click="focusMode = !focusMode">
          <span v-html="icon(focusMode ? 'minimize' : 'maximize')" />
        </button>
      </div>
    </div>

    <div class="vb-editor-body" :class="{ 'vb-split': showPreview && layout === 'split' }">
      <div v-show="mode === 'source' && layout !== 'preview'" class="vb-source-pane">
        <div ref="cmHost" class="vb-cm-host" />
      </div>
      <div v-show="mode === 'rich'" ref="richHost" class="vb-rich-pane" />
      <div v-if="showPreview" ref="previewRef" class="vb-preview" @click="onPreviewClick" @scroll="onPreviewScroll" v-html="previewHtml" />
    </div>

    <footer class="vb-writing-status">
      <div class="vb-dropdown-wrap">
        <button type="button" title="大纲" @click.stop="outlineOpen = !outlineOpen">
          <span v-html="icon('outline')" /> 大纲
        </button>
        <div v-if="outlineOpen" class="vb-dropdown-menu vb-outline-menu" @mousedown.stop>
          <div v-if="!outline.length" class="vb-outline-empty">暂无标题</div>
          <button v-for="(item, i) in outline" :key="item.pos" type="button" :style="{ paddingLeft: `${10 + (item.level - 1) * 12}px` }" @click="jumpToOutline(item.pos, i)">
            {{ item.title }}
          </button>
        </div>
      </div>
      <span>{{ wordCount }} 字</span>
      <span v-if="mode === 'source' && layout !== 'preview'">行 {{ lineNumber }}</span>
      <span class="vb-save-status"><span v-if="status" v-html="icon('check')" /> {{ status || '未保存' }}</span>
      <button type="button" class="vb-sync-scroll" :class="{ active: syncScroll }" :aria-pressed="syncScroll" @click="toggleSyncScroll">
        同步滚动
      </button>
    </footer>
  </div>
</template>
