/**
 * VanBlog Markdown 渲染管线（1:1 移植自 packages/admin/src/lib/markdownCodec.ts）
 * - GFM 表格 / 任务列表 / 删除线
 * - KaTeX 行内 $...$ 与块级 $$...$$ 公式（参与词法分析，不误改代码块）
 * - Mermaid 图表容器（由组件动态 import('mermaid') 渲染）
 * - Callout 提示块 :::tip / info / note / warning / danger
 * - 脚注 [^1] 与 [^1]: ...
 * - highlight.js 代码高亮 + 行号 + 复制按钮
 * - 摘要截断线 <!-- more -->
 * - DOMPurify 清洗（保留 MathML 与 data-* 属性）
 */
import DOMPurify from 'dompurify'
import hljs from 'highlight.js/lib/core'
import xml from 'highlight.js/lib/languages/xml'
import typescript from 'highlight.js/lib/languages/typescript'
import javascript from 'highlight.js/lib/languages/javascript'
import rust from 'highlight.js/lib/languages/rust'
import bash from 'highlight.js/lib/languages/bash'
import json from 'highlight.js/lib/languages/json'
import css from 'highlight.js/lib/languages/css'
import sql from 'highlight.js/lib/languages/sql'
import python from 'highlight.js/lib/languages/python'
import diff from 'highlight.js/lib/languages/diff'
import yaml from 'highlight.js/lib/languages/yaml'
import go from 'highlight.js/lib/languages/go'
import java from 'highlight.js/lib/languages/java'
import c from 'highlight.js/lib/languages/c'
import cpp from 'highlight.js/lib/languages/cpp'
import markdown from 'highlight.js/lib/languages/markdown'
import ini from 'highlight.js/lib/languages/ini'
import dockerfile from 'highlight.js/lib/languages/dockerfile'
import php from 'highlight.js/lib/languages/php'
import ruby from 'highlight.js/lib/languages/ruby'
import swift from 'highlight.js/lib/languages/swift'
import kotlin from 'highlight.js/lib/languages/kotlin'
import powershell from 'highlight.js/lib/languages/powershell'
import katex from 'katex'
import 'katex/contrib/mhchem'
import { Marked, Renderer, type Token, type Tokens } from 'marked'
import TurndownService from 'turndown'
import { gfm } from 'turndown-plugin-gfm'

const languages: Record<string, Parameters<typeof hljs.registerLanguage>[1]> = {
  xml, typescript, javascript, rust, bash, json, css, sql, python, diff, yaml,
  go, java, c, cpp, markdown, ini, dockerfile, php, ruby, swift, kotlin, powershell,
}
for (const [name, lang] of Object.entries(languages)) hljs.registerLanguage(name, lang)
hljs.registerAliases(['vue', 'html', 'svg'], { languageName: 'xml' })
hljs.registerAliases(['ts', 'tsx'], { languageName: 'typescript' })
hljs.registerAliases(['js', 'jsx', 'mjs'], { languageName: 'javascript' })
hljs.registerAliases(['sh', 'shell', 'zsh'], { languageName: 'bash' })
hljs.registerAliases(['rs'], { languageName: 'rust' })
hljs.registerAliases(['py'], { languageName: 'python' })
hljs.registerAliases(['yml'], { languageName: 'yaml' })
hljs.registerAliases(['ps1'], { languageName: 'powershell' })
hljs.registerAliases(['c++'], { languageName: 'cpp' })

export interface TocItem {
  id: string
  text: string
  level: number
}

export interface RenderResult {
  html: string
  toc: TocItem[]
  lineAnchors?: number[]
}

export const calloutKinds = ['info', 'note', 'tip', 'warning', 'danger'] as const
export type CalloutKind = (typeof calloutKinds)[number]

export function calloutMarkdown(kind: CalloutKind, title: string, body: string): string {
  const safe = title.replace(/["\r\n]/g, (c) => (c === '"' ? '”' : ' ')).replace(/[{}]/g, '')
  return `:::${kind}${safe ? `{title="${safe}"}` : ''}\n${body}\n:::`
}

function escapeHtml(raw: string): string {
  return String(raw || '')
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;')
}

function normalizeLang(raw?: string): string {
  const l = String(raw || '').trim().toLowerCase()
  const aliases: Record<string, string> = {
    vue: 'xml', html: 'xml', svg: 'xml', ts: 'typescript', tsx: 'typescript',
    js: 'javascript', jsx: 'javascript', sh: 'bash', shell: 'bash', zsh: 'bash',
    rs: 'rust', py: 'python', yml: 'yaml', 'c++': 'cpp', ps1: 'powershell',
  }
  return aliases[l] || l
}

function headingId(text: string, index: number): string {
  const base = text
    .toLowerCase()
    .replace(/<[^>]+>/g, '')
    .replace(/[^\p{L}\p{N}\s-]/gu, '')
    .trim()
    .replace(/\s+/g, '-')
  return `${base || 'section'}-${index}`
}

/** 与 VanBlog 一致的词法扩展：Callout / 脚注 / KaTeX 数学公式 */
function createMarkdownParser(rich: boolean) {
  return new Marked({
    gfm: true,
    breaks: false,
    extensions: [
      {
        name: 'vanblogCallout',
        level: 'block',
        start(src: string) {
          return src.search(/(?:^|\n):::(?:tip|info|note|warning|danger)\b/)
        },
        tokenizer(this: any, src: string) {
          const prefix = /^\n+/.exec(src)?.[0] || ''
          const body = src.slice(prefix.length)
          const match =
            /^:::(tip|info|note|warning|danger)(?:\{title="([^"\n]*)"\})?[ \t]*\n([\s\S]*?)^:::[ \t]*(?:\n|$)/m.exec(body)
          if (!match || match.index !== 0) return
          return {
            type: 'vanblogCallout',
            raw: prefix + match[0],
            kind: match[1],
            title: match[2],
            tokens: this.lexer.blockTokens(match[3]),
          }
        },
        renderer(this: any, token: any) {
          const titles: Record<string, string> = {
            tip: '提示', info: '相关信息', note: '注', warning: '注意', danger: '警告',
          }
          const title = escapeHtml(token.title || titles[token.kind])
          return `<aside class="vb-callout ${token.kind}" data-callout="${token.kind}" data-title="${title}">${this.parser.parse(token.tokens)}</aside>`
        },
      },
      {
        name: 'footnoteDefinition',
        level: 'block',
        start: (src: string) => src.search(/(?:^|\n) {0,3}\[\^[^\]\s]+\]:/),
        tokenizer(this: any, src: string) {
          const prefix = /^\n+/.exec(src)?.[0] || ''
          const m = /^ {0,3}\[\^([^\]\s]+)\]:[ \t]*([^\n]*(?:\n(?: {4}|\t)[^\n]*)*)(?:\n|$)/.exec(src.slice(prefix.length))
          if (m) {
            return {
              type: 'footnoteDefinition',
              raw: prefix + m[0],
              label: m[1],
              tokens: this.lexer.inlineTokens(m[2].replace(/\n(?: {4}|\t)/g, ' ')),
            }
          }
        },
        renderer(this: any, token: any) {
          const label = escapeHtml(token.label)
          const body = this.parser.parseInline(token.tokens)
          if (rich) return '<p>[^' + label + ']: ' + body + '</p>'
          return (
            '<p class="vb-footnote" id="vb-note-' + label + '"><sup>[' + label + ']</sup> ' + body + '</p>'
          )
        },
      },
      {
        name: 'footnoteReference',
        level: 'inline',
        start: (src: string) => src.indexOf('[^'),
        tokenizer(this: any, src: string) {
          const m = /^\[\^([^\]\s]+)\](?!\()/.exec(src)
          if (m) return { type: 'footnoteReference', raw: m[0], label: m[1] }
        },
        renderer(this: any, token: any) {
          if (rich) return escapeHtml(token.raw)
          const label = escapeHtml(token.label)
          return '<sup><a href="#vb-note-' + label + '">[' + label + ']</a></sup>'
        },
      },
      {
        name: 'displayMath',
        level: 'block',
        start: (src: string) => src.search(/(?:^|\n)\$\$[ \t]*\n/),
        tokenizer(this: any, src: string) {
          const prefix = /^\n+/.exec(src)?.[0] || ''
          const match = /^\$\$[ \t]*\n([\s\S]+?)\n\$\$[ \t]*(?:\n|$)/.exec(src.slice(prefix.length))
          if (match) return { type: 'displayMath', raw: prefix + match[0], text: match[1] }
        },
        renderer(this: any, token: any) {
          if (rich) {
            return '<pre><code class="language-katex-block">' + escapeHtml(token.text) + '</code></pre>'
          }
          return (
            '<div class="vb-katex-block my-3 overflow-x-auto">' +
            katex.renderToString(String(token.text).trim(), { displayMode: true, throwOnError: false }) +
            '</div>'
          )
        },
      },
      {
        name: 'bracketMath',
        level: 'block',
        start: (src: string) => src.search(/(?:^|\n)\\\[/),
        tokenizer(this: any, src: string) {
          const prefix = /^\n+/.exec(src)?.[0] || ''
          const match = /^\\\[[ \t]*\n?([\s\S]+?)\n?\\\][ \t]*(?:\n|$)/.exec(src.slice(prefix.length))
          if (match) return { type: 'bracketMath', raw: prefix + match[0], text: match[1] }
        },
        renderer(this: any, token: any) {
          if (rich) return '<pre><code class="language-katex-block">' + escapeHtml(token.text) + '</code></pre>'
          return '<div class="vb-katex-block my-3 overflow-x-auto">' +
            katex.renderToString(String(token.text).trim(), { displayMode: true, throwOnError: false, strict: false }) +
            '</div>'
        },
      },
      {
        name: 'inlineMath',
        level: 'inline',
        start: (src: string) => {
          const a = src.indexOf('$')
          const b = src.indexOf('\\(')
          return a < 0 ? b : b < 0 ? a : Math.min(a, b)
        },
        tokenizer(this: any, src: string) {
          const bracket = /^\\\((.+?)\\\)/.exec(src)
          if (bracket?.[1].trim()) return { type: 'inlineMath', raw: bracket[0], text: bracket[1] }
          const match = /^(\${1,2})(?!\$)([^\n$]+?)\1(?!\$)/.exec(src)
          if (match?.[2].trim()) return { type: 'inlineMath', raw: match[0], text: match[2] }
        },
        renderer(this: any, token: any) {
          if (rich) return escapeHtml(token.raw)
          return (
            '<span class="vb-katex-inline">' +
            katex.renderToString(String(token.text).trim(), { throwOnError: false, strict: false }) +
            '</span>'
          )
        },
      },
    ],
  })
}

const previewParser = createMarkdownParser(false)
const richParser = createMarkdownParser(true)

const DOMPURIFY_OPTIONS = {
  ADD_TAGS: [
    'math', 'semantics', 'mrow', 'mi', 'mo', 'mn', 'msup', 'msub', 'mfrac',
    'msqrt', 'mtable', 'mtr', 'mtd', 'mover', 'munder', 'mspace', 'annotation',
    'svg', 'path', 'g', 'foreignObject', 'figure', 'figcaption', 'aside', 'input',
  ],
  ADD_ATTR: [
    'data-mermaid', 'data-lang', 'data-line', 'data-callout', 'data-title',
    'data-copy-code', 'data-vanblog-more', 'data-zoomable', 'loading', 'decoding',
    'aria-hidden', 'aria-label', 'target', 'rel', 'id',
    'checked', 'type', 'viewBox', 'xmlns', 'style', 'class',
  ],
}

/** 渲染写文章实时预览（与 VanBlog renderMarkdownPreview 对齐） */
export function renderMarkdownPreview(source: string, options: { copyLabel?: string; withToc?: boolean; withLineAnchors?: boolean } = {}): RenderResult {
  const copyLabel = options.copyLabel ?? '复制代码'
  const toc: TocItem[] = []
  let headingIndex = 0

  const renderer = new Renderer()
  renderer.heading = function (token: Tokens.Heading): string {
    const inner = this.parser.parseInline(token.tokens)
    const plain = inner.replace(/<[^>]+>/g, '').trim()
    const id = headingId(plain, headingIndex++)
    if (options.withToc && (token.depth === 1 || token.depth === 2 || token.depth === 3)) {
      toc.push({ id, text: plain, level: token.depth })
    }
    const anchor = options.withToc
      ? `<a class="heading-anchor" href="#${id}" aria-label="链接到此标题">#</a>`
      : ''
    return `<h${token.depth} id="${id}">${inner}${anchor}</h${token.depth}>\n`
  }
  renderer.image = function ({ href, title, text }: Tokens.Image): string {
    const src = escapeHtml(String(href || ''))
    const alt = escapeHtml(String(text || ''))
    const caption = title ? `<figcaption>${escapeHtml(title)}</figcaption>` : ''
    return `<figure class="vb-figure"><img src="${src}" alt="${alt}" loading="lazy" decoding="async" data-zoomable="true" />${caption}</figure>`
  }
  renderer.html = function ({ text }: Tokens.HTML): string {
    return text.replace(/<!--\s*more\s*-->/gi, '<div class="vb-more-divider">摘要截断线 (more)</div>')
  }
  renderer.paragraph = function (token: Tokens.Paragraph): string {
    const image = token.tokens.length === 1 && token.tokens[0]
    if (image && image.type === 'image' && (image as Tokens.Image).title) {
      return (
        '<figure>' +
        this.parser.parseInline(token.tokens) +
        '<figcaption>' +
        escapeHtml((image as Tokens.Image).title!) +
        '</figcaption></figure>'
      )
    }
    return `<p>${this.parser.parseInline(token.tokens)}</p>\n`
  }
  renderer.code = function ({ text, lang }: Tokens.Code): string {
    const rawLang = String(lang || '').trim().toLowerCase()
    if (rawLang === 'mermaid') {
      return `<div class="vb-mermaid-block my-3 rounded-lg border border-border bg-card p-3 overflow-x-auto" data-mermaid="${encodeURIComponent(text)}"><pre class="text-xs text-muted-foreground">${escapeHtml(text)}</pre></div>`
    }
    const mapped = normalizeLang(rawLang)
    let highlighted = ''
    try {
      if (mapped && hljs.getLanguage(mapped)) {
        highlighted = hljs.highlight(text, { language: mapped }).value
      } else {
        highlighted = hljs.highlightAuto(text).value
      }
    } catch {
      highlighted = escapeHtml(text)
    }
    const numbered = highlighted
      .split('\n')
      .map(
        (line, i) =>
          `<span class="vb-code-line" data-line="${i + 1}"><span class="vb-line-no" aria-hidden="true">${i + 1}</span><span class="vb-line-content">${line}</span></span>`,
      )
      .join('')
    const language = escapeHtml(rawLang || 'text')
    const lineCount = text.split('\n').length
    const copyIcon =
      '<svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">' +
      '<rect x="9" y="9" width="13" height="13" rx="2"/><path d="M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1"/></svg>'
    return (
      '<div class="vb-code-block" data-lang="' + language + '">' +
      '<div class="vb-code-toolbar">' +
      '<span class="vb-code-dots" aria-hidden="true"><i></i><i></i><i></i></span>' +
      '<span class="vb-code-lang">' + language + '</span>' +
      '<span class="vb-code-count">' + lineCount + ' 行</span>' +
      '</div>' +
      '<pre><code>' + numbered + '</code></pre>' +
      '<div class="vb-code-foot">' +
      '<span class="vb-code-foot-hint">' + language + '</span>' +
      '<button type="button" class="vb-copy-code" data-copy-code="true" aria-label="复制代码">' +
      copyIcon + '<span>' + escapeHtml(copyLabel) + '</span></button>' +
      '</div></div>'
    )
  }

  const html = previewParser.parse(String(source || ''), { renderer }) as string
  const clean = DOMPurify.sanitize(html, DOMPURIFY_OPTIONS).replace(
    /<a href="(https?:\/\/[^"]+)"/g,
    '<a href="$1" target="_blank" rel="noopener noreferrer"',
  )
  let lineAnchors: number[] | undefined
  if (options.withLineAnchors) {
    const rawSrc = String(source || '')
    const tokens = previewParser.lexer(rawSrc) as Array<Token & { raw?: string }>
    lineAnchors = []
    let cursor = 0
    for (const token of tokens) {
      if (token.type === 'space') continue
      const raw = token.raw || ''
      const idx = raw ? rawSrc.indexOf(raw, cursor) : cursor
      const at = idx >= 0 ? idx : cursor
      lineAnchors.push(rawSrc.slice(0, at).split('\n').length)
      if (idx >= 0) cursor = idx + raw.length
    }
  }
  return { html: clean, toc, lineAnchors }
}

/** 前台文章渲染（共享同一套扩展，支持 KaTeX / Mermaid / Callout / 脚注） */
export function renderMarkdown(source: string): RenderResult {
  return renderMarkdownPreview(source, { withToc: true })
}

/** 渲染供 TipTap 富文本模式使用的 HTML */
export function markdownToTiptapHtml(source: string): string {
  const renderer = new Renderer()
  renderer.html = function ({ text }: Tokens.HTML): string {
    return text.replace(/<!--\s*more\s*-->/gi, '<hr data-vanblog-more="true" />')
  }
  renderer.listitem = function (token: Tokens.ListItem): string {
    const body = this.parser.parse(token.tokens || [])
    if (token.task) {
      return `<li data-type="taskItem" data-checked="${token.checked ? 'true' : 'false'}">${body}</li>`
    }
    return `<li>${body}</li>`
  }
  renderer.list = function (token: Tokens.List): string {
    const isTask = Array.isArray(token.items) && token.items.some((i: any) => i.task)
    const body = (token.items || []).map((item: any) => renderer.listitem.call(this, item)).join('')
    if (isTask) return '<ul data-type="taskList">' + body + '</ul>'
    const tag = token.ordered ? 'ol' : 'ul'
    const start = token.ordered && token.start !== 1 ? ' start="' + Number(token.start) + '"' : ''
    return '<' + tag + start + '>' + body + '</' + tag + '>'
  }
  return richParser.parse(String(source || ''), { renderer }) as string
}

/** TipTap HTML → GFM Markdown（对应 VanBlog tiptapHtmlToMarkdown） */
const turndown = new TurndownService({
  headingStyle: 'atx',
  codeBlockStyle: 'fenced',
  bulletListMarker: '-',
  emDelimiter: '*',
})
turndown.use(gfm)
const baseEscape = turndown.escape.bind(turndown)
turndown.escape = (text: string) =>
  text
    .split(/(\[\^[^\]\s]+\])/g)
    .map((part, i) => (i % 2 ? part : baseEscape(part)))
    .join('')

turndown.addRule('vanblogCallout', {
  filter: (node) =>
    node.nodeName === 'ASIDE' &&
    calloutKinds.includes((node as HTMLElement).getAttribute('data-callout') as CalloutKind),
  replacement(content, node) {
    const el = node as HTMLElement
    return '\n\n' + calloutMarkdown(
      el.getAttribute('data-callout') as CalloutKind,
      el.getAttribute('data-title') || '',
      content.trim(),
    ) + '\n\n'
  },
})
turndown.addRule('vanblogMoreDivider', {
  filter: (node) =>
    node.nodeName === 'HR' && (node as HTMLElement).getAttribute('data-vanblog-more') === 'true',
  replacement: () => '\n\n<!-- more -->\n\n',
})
turndown.addRule('tiptapTaskList', {
  filter: (node) => node.nodeName === 'UL' && (node as HTMLElement).getAttribute('data-type') === 'taskList',
  replacement: (content) => `\n${content.trim()}\n\n`,
})
turndown.addRule('tiptapTaskItem', {
  filter: (node) => node.nodeName === 'LI' && (node as HTMLElement).getAttribute('data-type') === 'taskItem',
  replacement: (content, node) => {
    const checked = (node as HTMLElement).getAttribute('data-checked') === 'true'
    const clean = content.trim().replace(/\n+/g, '\n  ')
    return `- [${checked ? 'x' : ' '}] ${clean}\n`
  },
})
turndown.addRule('fencedCodeWithLang', {
  filter: (node) => node.nodeName === 'PRE' && node.firstChild?.nodeName === 'CODE',
  replacement: (_content, node) => {
    const codeEl = node.firstChild as HTMLElement
    const cls = codeEl.getAttribute('class') || ''
    const m = cls.match(/language-([\w+-]+)/)
    const lang = m ? m[1] : ''
    const text = (codeEl.textContent || '').replace(/\n$/, '')
    if (lang === 'katex-block') return `\n\n$$\n${text}\n$$\n\n`
    return `\n\n\`\`\`${lang}\n${text}\n\`\`\`\n\n`
  },
})

function normalizeTiptapTables(html: string): string {
  return html.replace(/<table\b[^>]*>([\s\S]*?)<\/table>/gi, (_full, inner: string) => {
    const cleaned = inner
      .replace(/<colgroup[\s\S]*?<\/colgroup>/gi, '')
      .replace(/<(th|td)\b[^>]*>([\s\S]*?)<\/\1>/gi, (_m, tag: string, cell: string) => {
        const unwrapped = cell
          .replace(/^\s*<p\b[^>]*>/i, '')
          .replace(/<\/p>\s*$/i, '')
          .replace(/<\/p>\s*<p\b[^>]*>/gi, '<br>')
          .trim()
        return `<${tag}>${unwrapped}</${tag}>`
      })
    const tbodyMatch = cleaned.match(/<tbody\b[^>]*>([\s\S]*?)<\/tbody>/i)
    if (tbodyMatch && !/<thead\b/i.test(cleaned)) {
      const rows = tbodyMatch[1].match(/<tr\b[^>]*>[\s\S]*?<\/tr>/gi) || []
      const firstRow = rows[0] || ''
      if (firstRow && /<th\b/i.test(firstRow)) {
        return `<table><thead>${firstRow}</thead><tbody>${rows.slice(1).join('')}</tbody></table>`
      }
    }
    return `<table>${cleaned}</table>`
  })
}

export function tiptapHtmlToMarkdown(html: string): string {
  return String(turndown.turndown(normalizeTiptapTables(html || '')) || '').replace(/\n{3,}/g, '\n\n').trim()
}

/** 动态加载 Mermaid 并渲染预览中所有 .vb-mermaid-block */
let mermaidLoadPromise: Promise<any> | null = null
export async function renderMermaidBlocks(container: HTMLElement | null, dark = false): Promise<void> {
  if (!container) return
  const nodes = container.querySelectorAll<HTMLElement>('.vb-mermaid-block[data-mermaid]')
  if (!nodes.length) return
  if (!mermaidLoadPromise) mermaidLoadPromise = import('mermaid')
  try {
    const mod = await mermaidLoadPromise
    const mermaid = mod.default
    mermaid.initialize({
      startOnLoad: false,
      theme: dark ? 'dark' : 'default',
      securityLevel: 'strict',
    })
    for (let i = 0; i < nodes.length; i++) {
      const el = nodes[i]
      const code = decodeURIComponent(el.getAttribute('data-mermaid') || '')
      try {
        const { svg } = await mermaid.render(`vb-mmd-${Date.now()}-${i}`, code)
        el.innerHTML = svg
      } catch {
        // 保留原始代码作为降级显示
      }
    }
  } catch {
    // mermaid 加载失败时保留代码块
  }
}
