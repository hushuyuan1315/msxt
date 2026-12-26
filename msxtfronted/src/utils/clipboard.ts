/** 统一剪贴板复制：优先 Clipboard API，非 HTTPS/无权限时降级 execCommand */
export async function copyText(text: string): Promise<boolean> {
  if (!text) return false
  try {
    if (navigator.clipboard?.writeText) {
      await navigator.clipboard.writeText(text)
      return true
    }
  } catch {
    // 降级到隐藏 textarea
  }
  try {
    const ta = document.createElement('textarea')
    ta.value = text
    ta.setAttribute('readonly', '')
    ta.style.position = 'fixed'
    ta.style.left = '-9999px'
    document.body.appendChild(ta)
    ta.select()
    const ok = document.execCommand('copy')
    ta.remove()
    return ok
  } catch {
    return false
  }
}

/** 从 .vb-code-block 中提取纯代码（自动剔除行号） */
export function extractCodeFromBlock(block: Element | null): string {
  if (!block) return ''
  const lines = block.querySelectorAll('.vb-line-content')
  if (lines.length) return Array.from(lines, (l) => l.textContent ?? '').join('\n')
  return block.querySelector('code')?.textContent ?? ''
}

/** 处理代码块复制按钮点击，返回是否复制成功 */
export async function handleCodeCopy(target: EventTarget | null): Promise<boolean> {
  const btn = (target as HTMLElement | null)?.closest<HTMLButtonElement>('.vb-copy-code')
  if (!btn) return false
  const code = extractCodeFromBlock(btn.closest('.vb-code-block'))
  const ok = await copyText(code)
  if (ok) {
    btn.classList.add('copied')
    btn.dataset.state = 'copied'
    window.clearTimeout(Number(btn.dataset.timer || 0))
    btn.dataset.timer = String(window.setTimeout(() => {
      btn.classList.remove('copied')
      delete btn.dataset.state
    }, 1800))
  }
  return ok
}
