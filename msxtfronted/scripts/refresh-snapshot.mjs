/**
 * 一键刷新线上静态快照（解决「后台转草稿/发文章/改置顶，匿名访客仍看到旧内容」）。
 *
 * 用途：可选的「0 次访客 Worker 请求」纯静态模式。
 * 默认日常使用后台右上角「↻ 发布公开快照」即可（D1 -> KV，访客约 1 次轻量请求/访问）；
 * 如果希望访客彻底 0 次 Worker 请求，才用本脚本把 D1 当前数据固化为 Static Assets。
 *
 * 原理：匿名访客的公开 GET 全部命中 public/data/bootstrap.json（0 次 Worker 请求），
 * 因此每次内容变更后，必须从线上 D1 重新导出快照、重建前端并重新部署 Worker/Assets。
 *
 * 用法（在 msxtfronted 目录，需已登录 npx wrangler）：
 *   node scripts/refresh-snapshot.mjs https://你的域名 [--no-deploy]
 * 也可通过环境变量 MSXT_SITE_URL 指定；仓库中不写死任何真实域名。
 * --no-deploy：只更新 bootstrap.json 和 dist，不执行 wrangler deploy
 */
import { writeFileSync } from 'node:fs'
import { spawnSync } from 'node:child_process'
import { fileURLToPath } from 'node:url'
import { dirname, resolve } from 'node:path'

const argv = process.argv.slice(2)
const noDeploy = argv.includes('--no-deploy')
const base = (
  argv.find((a) => !a.startsWith('--')) ||
  process.env.MSXT_SITE_URL ||
  ''
).replace(/\/+$/, '')
if (!/^https?:\/\//.test(base)) {
  console.error('请传入站点地址：node scripts/refresh-snapshot.mjs https://你的域名 [--no-deploy]')
  process.exit(1)
}
const root = resolve(dirname(fileURLToPath(import.meta.url)), '..')
const outFile = resolve(root, 'public/data/bootstrap.json')
const workerDir = resolve(root, '../msxtworker')

function run(cmd, args, cwd) {
  const isWin = process.platform === 'win32'
  const line = [cmd, ...args].join(' ')
  const res = isWin
    ? spawnSync(line, [], { cwd, shell: true, stdio: 'inherit' })
    : spawnSync(cmd, args, { cwd, stdio: 'inherit' })
  if (res.error || res.status !== 0) {
    throw new Error(`命令执行失败：${line}（exit=${res.status ?? 'unknown'}）`)
  }
}

const url = `${base}/api/snapshot?t=${Date.now()}`
const res = await fetch(url, {
  cache: 'no-store',
  headers: { 'Cache-Control': 'no-cache', Pragma: 'no-cache' },
})
if (!res.ok) {
  console.error(`[失败] 拉取线上快照出错：${res.status} ${url}`)
  console.error('请确认站点地址正确、Worker 路由已上线。')
  process.exit(1)
}
const data = await res.json()
if (!Array.isArray(data.posts)) {
  console.error('[失败] 返回内容缺少 posts 数组，未写入文件。')
  process.exit(1)
}
writeFileSync(outFile, JSON.stringify(data), 'utf8')
const published = data.posts.filter((p) => p.status === 'published').length
const pinned = data.posts.filter((p) => p.pinned).length
console.log(`[1/3] 已导出线上快照 -> ${outFile}（${published} 篇已发布，${pinned} 篇置顶，共 ${data.posts.length} 篇）`)

run('npm', ['run', 'build'], root)
console.log('[2/3] 前端已重新构建 -> dist')

if (noDeploy) {
  console.log('[3/3] 已跳过部署（--no-deploy）；需要上线时请在 msxtworker 目录执行 npx wrangler deploy')
} else {
  console.log('[3/3] 正在部署 Worker + Static Assets…')
  run('npx', ['wrangler', 'deploy'], workerDir)
  console.log('[完成] 线上快照已刷新，匿名访客现在看到的是最新内容。')
}
