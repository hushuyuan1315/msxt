/** 兼容入口：统一使用与 VanBlog 对齐的 Markdown 渲染管线 */
export { renderMarkdown, renderMarkdownPreview, renderMermaidBlocks, calloutMarkdown, calloutKinds } from './markdownCodec'
export type { CalloutKind, RenderResult, TocItem } from './markdownCodec'
