/**
 * 从运行中的后端导出完整公开静态快照到 public/data/bootstrap.json。
 * 之后重新构建并部署，前台页面即可全部由 Cloudflare Static Assets 提供（0 次 Worker 请求）。
 *
 * 用法：node scripts/gen-snapshot.mjs [http://127.0.0.1:3001]
 */
import { writeFileSync, mkdirSync } from 'node:fs'
import { fileURLToPath } from 'node:url'
import { dirname, resolve } from 'node:path'

const base = process.argv[2] || 'http://127.0.0.1:3001'
const outDir = resolve(dirname(fileURLToPath(import.meta.url)), '../public/data')
const outFile = resolve(outDir, 'bootstrap.json')

const res = await fetch(`${base}/api/snapshot`)
if (!res.ok) {
  console.error(`快照导出失败：${res.status} ${await res.text()}`)
  process.exit(1)
}
const data = await res.json()
mkdirSync(outDir, { recursive: true })
writeFileSync(outFile, JSON.stringify(data), 'utf8')
console.log(
  `已生成静态快照 ${outFile}：` +
    `${data.posts?.length ?? 0} 篇文章 / ${data.projects?.length ?? 0} 个项目 / ` +
    `${data.contacts?.length ?? 0} 条联系方式 / ${(JSON.stringify(data).length / 1024).toFixed(1)} KB`,
)
