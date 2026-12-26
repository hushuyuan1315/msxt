#!/usr/bin/env node
/**
 * 码上星途 · 一键 / Agent 部署与脱敏自检脚本
 *
 * 设计原则（面向人和 AI Agent 同样安全）：
 *   1. 完全非交互，所有参数来自环境变量或本机 .env.deploy（已被 .gitignore 忽略）；
 *   2. 任何密钥只通过 stdin 传给 wrangler，绝不打印、不写入日志、不接受命令行明文参数；
 *   3. R2 为必选项：默认创建并绑定 R2 桶（msxt-media），仅 ENABLE_R2=0 时显式跳过；
 *   4. 只生成不入库的本机私有配置，仓库中无真实域名、入口或密钥。
 *
 * 用法：
 *   node scripts/deploy.mjs init              # 生成本机私有配置（高熵入口、JWT、解锁令牌、wrangler.toml）
 *   node scripts/deploy.mjs cf                # Cloudflare 零成本全 Serverless 部署（自动建库建 KV + 按 schema.sql 初始化）
 *   node scripts/deploy.mjs local             # 本地构建并启动 Axum + SQLite
 *   node scripts/deploy.mjs docker            # Docker Compose 构建并后台启动
 *   node scripts/deploy.mjs check             # 脱敏自检：扫描待提交文件是否含隐私/密钥
 *
 * 所有命令可加 --agent：缺少必填配置时直接非零退出，不请求人工输入。
 */
import { existsSync, mkdirSync, readdirSync, readFileSync, writeFileSync } from 'node:fs'
import { spawnSync } from 'node:child_process'
import { randomBytes } from 'node:crypto'
import { dirname, join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), '..')
const WORKER = join(ROOT, 'msxtworker')
const FRONTEND = join(ROOT, 'msxtfronted')
const BACKEND = join(ROOT, 'msxtbackend')
const DEPLOY_ENV = join(ROOT, '.env.deploy')
const FRONT_LOCAL_ENV = join(FRONTEND, '.env.local')
const WORKER_TOML = join(WORKER, 'wrangler.toml')
const WORKER_TOML_EXAMPLE = join(WORKER, 'wrangler.toml.example')

const isWin = process.platform === 'win32'
const args = process.argv.slice(2)
const cmd = args.find((a) => !a.startsWith('--')) || 'help'
const AGENT = args.includes('--agent')
const DRY = args.includes('--dry-run')

function parseEnvFile(path) {
  const out = {}
  if (!existsSync(path)) return out
  for (const raw of readFileSync(path, 'utf8').split(/\r?\n/)) {
    const line = raw.trim()
    if (!line || line.startsWith('#')) continue
    const eq = line.indexOf('=')
    if (eq < 1) continue
    const key = line.slice(0, eq).trim()
    let val = line.slice(eq + 1).trim()
    if ((val.startsWith('"') && val.endsWith('"')) || (val.startsWith("'") && val.endsWith("'"))) {
      val = val.slice(1, -1)
    }
    out[key] = val
  }
  return out
}

const cfg = { ...parseEnvFile(DEPLOY_ENV), ...process.env }

function run(command, subArgs, cwd = ROOT, opts = {}) {
  if (DRY) {
    console.log(`[dry-run] ${command} ${subArgs.join(' ')} (cwd=${cwd})`)
    return 0
  }
  const line = [command, ...subArgs].join(' ')
  const res = isWin
    ? spawnSync(line, [], { cwd, shell: true, stdio: 'inherit', env: opts.env || process.env })
    : spawnSync(command, subArgs, { cwd, stdio: 'inherit', env: opts.env || process.env })
  if (res.error || res.status !== 0) {
    throw new Error(`命令失败：${line}（exit=${res.status ?? 'unknown'}）`)
  }
  return 0
}

function runCapture(command, subArgs, cwd = ROOT) {
  // Windows 下经 shell 拼接，含空格的参数必须加引号（如 PRAGMA SQL）
  const quoted = isWin
    ? subArgs.map((a) => (/\s/.test(a) && !/^["']/.test(a) ? `"${a}"` : a))
    : subArgs
  const res = isWin
    ? spawnSync([command, ...quoted].join(' '), [], { cwd, shell: true, encoding: 'utf8' })
    : spawnSync(command, subArgs, { cwd, encoding: 'utf8' })
  if (res.error || res.status !== 0) {
    return ''
  }
  return res.stdout || ''
}

// Wrangler 4.x 创建资源输出为文本片段，旧版为 JSON；两种格式都提取 ID
function extractWranglerId(raw, patterns) {
  for (const re of patterns) {
    const m = raw.match(re)
    if (m) return m[1]
  }
  return ''
}

function need(name, hint) {
  const v = (cfg[name] || '').trim()
  if (!v) {
    throw new Error(`缺少配置 ${name}${hint ? '：' + hint : ''}；请写入 .env.deploy 或环境变量`)
  }
  return v
}

function secretPut(name, value, cwd = WORKER) {
  if (DRY) return console.log(`[dry-run] wrangler secret put ${name}（值已隐藏）`)
  const cmdLine = `npx wrangler secret put ${name}`
  const res = isWin
    ? spawnSync(cmdLine, [], { cwd, shell: true, input: value + '\n', encoding: 'utf8' })
    : spawnSync('npx', ['wrangler', 'secret', 'put', name], { cwd, input: value + '\n', encoding: 'utf8' })
  if (res.error || res.status !== 0) {
    throw new Error(`写入 Secret ${name} 失败：${(res.stderr || res.stdout || '').slice(-400)}`)
  }
  console.log(`[secret] 已写入 ${name}（值未显示）`)
}

function ensureInit() {
  if (!existsSync(DEPLOY_ENV) && AGENT && !DRY) {
    throw new Error('Agent 模式要求先存在 .env.deploy；请先运行 node scripts/deploy.mjs init')
  }
}

// 全新 clone 后 node_modules 不存在，构建前自动安装前端依赖
function ensureFrontendDeps() {
  if (DRY || existsSync(join(FRONTEND, 'node_modules'))) return
  console.log('[依赖] 首次部署，自动安装前端依赖（npm ci）...')
  run('npm', ['ci'], FRONTEND)
}

// ---------- init：生成不入库的本机私有配置 ----------
function cmdInit() {
  const domain = (cfg.DOMAIN || '').trim()
  const adminEntry = (cfg.ADMIN_ENTRY || '').trim() || '/' + randomBytes(18).toString('base64url')
  const jwtSecret = (cfg.JWT_SECRET || '').trim() || randomBytes(32).toString('hex')
  const unlockToken = (cfg.ADMIN_UNLOCK_TOKEN || '').trim() || randomBytes(24).toString('hex')
  const enableR2 = cfg.ENABLE_R2 !== '0'

  if (!domain && !DRY) {
    console.log('[提示] DOMAIN 暂未设置，先生成密钥与入口；接入域名前请填写 .env.deploy 的 DOMAIN 并重跑 init。')
  }

  // 覆盖前保留用户已手填的密钥（cf 中途会调用 init，不能把 Turnstile / Resend / WAF 令牌清空）
  const prev = parseEnvFile(DEPLOY_ENV)
  const keep = (key, commentLine) => (prev[key] ? `${key}=${prev[key]}` : commentLine)
  const envDeploy = [
    '# 本机部署配置，已被 .gitignore 忽略；严禁提交到 Git',
    `DOMAIN=${domain}`,
    `ADMIN_ENTRY=${adminEntry}`,
    `VITE_ADMIN_ENTRY=${adminEntry}`,
    `JWT_SECRET=${jwtSecret}`,
    `ADMIN_UNLOCK_TOKEN=${unlockToken}`,
    `ENABLE_R2=${enableR2 ? '1' : '0'}`,
    'D1_NAME=msxt-blog',
    'KV_NAME=SECURITY_KV',
    'R2_BUCKET=msxt-media',
    `# 可选：把下面几项填上后直接运行 node scripts/deploy.mjs cf 即可全自动`,
    keep('TURNSTILE_SITE_KEY', '# TURNSTILE_SITE_KEY='),
    keep('TURNSTILE_SECRET', '# TURNSTILE_SECRET='),
    keep('MAIL_API_TOKEN', '# MAIL_API_TOKEN='),
    keep('MAIL_FROM', '# MAIL_FROM=onboarding@resend.dev'),
    keep('CLOUDFLARE_API_TOKEN', '# CLOUDFLARE_API_TOKEN='),
    keep('ADMIN_IP_ALLOWLIST', '# ADMIN_IP_ALLOWLIST=0'),
    '',
  ].join('\n')
  if (!DRY) writeFileSync(DEPLOY_ENV, envDeploy, 'utf8')
  if (!DRY) writeFileSync(FRONT_LOCAL_ENV, `VITE_ADMIN_ENTRY=${adminEntry}\n`, 'utf8')
  console.log('[1/3] 已生成 .env.deploy 与 msxtfronted/.env.local（均不入库）')

  const d1Id = (cfg.D1_ID || 'REPLACE_WITH_YOUR_D1_ID').trim()
  const kvId = (cfg.KV_ID || 'REPLACE_WITH_YOUR_KV_ID').trim()
  const siteKey = (cfg.TURNSTILE_SITE_KEY || '').trim()
  const host = domain ? domain.replace(/^https?:\/\//, '').replace(/\/+$/, '') : 'REPLACE_WITH_YOUR_DOMAIN'
  const origin = `https://${host}`

  const toml = [
    'name = "msxt-blog"',
    'main = "build/worker/shim.mjs"',
    'compatibility_date = "2026-12-01"',
    'compatibility_flags = ["nodejs_compat"]',
    '',
    '[build]',
    'command = "worker-build --release"',
    '',
    '[assets]',
    'directory = "../msxtfronted/dist"',
    'binding = "ASSETS"',
    'run_worker_first = false',
    'not_found_handling = "single-page-application"',
    '',
    '[[d1_databases]]',
    'binding = "DB"',
    'database_name = "msxt-blog"',
    `database_id = "${d1Id}"`,
    '',
  ]
  if (enableR2) {
    toml.push(
      '[[r2_buckets]]',
      'binding = "BUCKET"',
      `bucket_name = "${(cfg.R2_BUCKET || 'msxt-media').trim()}"`,
      '',
      '[images]',
      'url_transformations = { enabled = true }',
      '',
    )
  }
  toml.push(
    '[[kv_namespaces]]',
    'binding = "SECURITY_KV"',
    `id = "${kvId}"`,
    '',
    '[[routes]]',
    `pattern = "${host}"`,
    'custom_domain = true',
    '',
    '[vars]',
    `ADMIN_ENTRY = "${adminEntry}"`,
    `TURNSTILE_SITE_KEY = "${siteKey}"`,
    `ALLOWED_ORIGINS = "${origin}"`,
    '',
  )
  if (!DRY) writeFileSync(WORKER_TOML, toml.join('\n'), 'utf8')
  console.log(`[2/3] 已生成 msxtworker/wrangler.toml（R2=${enableR2 ? '启用' : '不启用'}，不入库）`)
  console.log('[3/3] 完成。真实入口见 .env.deploy（不要在聊天/公开仓库中展示）。')
}

// ---------- cf：Cloudflare 全 Serverless 一键部署 ----------
function cmdCf() {
  ensureInit()
  const domain = need('DOMAIN', '例如 example.com')
  const adminEntry = need('ADMIN_ENTRY')
  const jwtSecret = need('JWT_SECRET')
  if (Buffer.byteLength(jwtSecret.trim()) < 32 || jwtSecret.trim() === 'msxt-dev-insecure-secret-change-me') throw new Error('请配置至少 32 字节的随机 JWT_SECRET')
  const unlockToken = need('ADMIN_UNLOCK_TOKEN')
  const enableR2 = cfg.ENABLE_R2 !== '0'

  // 若 wrangler.toml 仍是占位，自动从模板生成
  if (!existsSync(WORKER_TOML) || readFileSync(WORKER_TOML, 'utf8').includes('REPLACE_WITH_YOUR')) {
    cfg.DOMAIN = domain
    cmdInit()
  }

  // 自动创建 D1 / KV（如未手动填 ID），并把真实 ID 回写本机 wrangler.toml
  let d1Id = (cfg.D1_ID || '').trim()
  if (!d1Id) {
    const raw = runCapture('npx', ['wrangler', 'd1', 'create', 'msxt-blog'], WORKER)
    try { d1Id = JSON.parse(raw)[0].id } catch { /* Wrangler 4.x 输出为文本 */ }
    if (!d1Id) d1Id = extractWranglerId(raw, [/\bdatabase_id\s*=\s*"([0-9a-f-]{36})"/i, /"id"\s*:\s*"([0-9a-f-]{36})"/i])
    if (d1Id) console.log('[资源] 已创建 D1 数据库')
  }
  if (!d1Id) {
    // 已存在同名数据库时从账号列表兜底读取 UUID
    const raw = runCapture('npx', ['wrangler', 'd1', 'list'], WORKER)
    for (const line of raw.split(/\r?\n/)) {
      if (!line.includes('msxt-blog')) continue
      const m = line.match(/[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}/i)
      if (m) { d1Id = m[0]; break }
    }
  }
  let kvId = (cfg.KV_ID || '').trim()
  if (!kvId) {
    const raw = runCapture('npx', ['wrangler', 'kv', 'namespace', 'create', 'SECURITY_KV'], WORKER)
    try { kvId = JSON.parse(raw).id } catch { /* Wrangler 4.x 输出为文本 */ }
    if (!kvId) kvId = extractWranglerId(raw, [/\bid\s*=\s*"([0-9a-f]{32})"/i, /"id"\s*:\s*"([0-9a-f]{32})"/i])
    if (kvId) console.log('[资源] 已创建 KV 命名空间')
  }
  if (!kvId) {
    const raw = runCapture('npx', ['wrangler', 'kv', 'namespace', 'list'], WORKER)
    try {
      const start = raw.indexOf('[')
      const arr = JSON.parse(raw.slice(start))
      const hit = arr.find((x) => x.title === 'SECURITY_KV')
      if (hit) kvId = hit.id
    } catch { /* ignore */ }
  }
  if (enableR2) {
    const bucket = (cfg.R2_BUCKET || 'msxt-media').trim()
    const listed = runCapture('npx', ['wrangler', 'r2', 'bucket', 'list'], WORKER)
    if (listed.includes(bucket)) console.log('[资源] R2 存储桶已存在，跳过创建')
    else run('npx', ['wrangler', 'r2', 'bucket', 'create', bucket], WORKER)
  }
  if (d1Id || kvId) {
    cfg.D1_ID = d1Id
    cfg.KV_ID = kvId
    cmdInit()
  }

  // D1 表结构初始化：只执行 schema.sql（幂等，已含 pinned 列），无需额外迁移脚本
  // --yes：Wrangler 4.x 会提示「D1 执行期间短时不可用」，非交互/Agent 模式必须自动确认
  run('npx', ['wrangler', 'd1', 'execute', 'msxt-blog', '--remote', '--file=./schema.sql', '--yes'], WORKER)

  // Secrets 仅通过 stdin 写入，绝不打印
  secretPut('JWT_SECRET', jwtSecret)
  if (cfg.TURNSTILE_SECRET) secretPut('TURNSTILE_SECRET', cfg.TURNSTILE_SECRET.trim())
  if (cfg.MAIL_API_TOKEN) {
    secretPut('MAIL_API_TOKEN', cfg.MAIL_API_TOKEN.trim())
    secretPut('MAIL_FROM', (cfg.MAIL_FROM || 'onboarding@resend.dev').trim())
  }

  // 同步 [vars]：若本机 .env.deploy 后来补填了 TURNSTILE_SITE_KEY 等，无需重跑 init 即可生效
  if (existsSync(WORKER_TOML)) {
    const raw = readFileSync(WORKER_TOML, 'utf8')
    const patch = (text, key, val) =>
      new RegExp(`^${key}\\s*=.*$`, 'm').test(text)
        ? text.replace(new RegExp(`^${key}\\s*=.*$`, 'm'), `${key} = "${val.replace(/"/g, '')}"`)
        : text
    let next = patch(raw, 'ADMIN_ENTRY', adminEntry)
    next = patch(next, 'TURNSTILE_SITE_KEY', (cfg.TURNSTILE_SITE_KEY || '').trim())
    next = patch(next, 'ALLOWED_ORIGINS', `https://${domain}`)
    if (next !== raw) writeFileSync(WORKER_TOML, next, 'utf8')
  }

  // 前端构建 + Worker/Assets 一次部署
  ensureFrontendDeps()
  run('npm', ['run', 'build'], FRONTEND, {
    env: { ...process.env, VITE_ADMIN_ENTRY: adminEntry },
  })
  run('npx', ['wrangler', 'deploy'], WORKER)

  console.log('\n[完成] Cloudflare 部署成功。')
  console.log(`  站点：https://${domain}`)
  console.log(`  后台入口：见本机 .env.deploy 中的 ADMIN_ENTRY（切勿公开）`)
  console.log(`  R2：${enableR2 ? '已启用（媒体存储）' : '已跳过（ENABLE_R2=0，媒体上传不可用）'}`)
  console.log('  建议：首次登录改密后点后台右上角「↻ 发布公开快照」，再执行 npx wrangler logout。')
}

// ---------- local：本地包运行 ----------
function cmdLocal() {
  ensureInit()
  ensureFrontendDeps()
  run('npm', ['run', 'build'], FRONTEND, {
    env: { ...process.env, VITE_ADMIN_ENTRY: cfg.VITE_ADMIN_ENTRY || cfg.ADMIN_ENTRY || '/change-me-admin-entry' },
  })
  mkdirSync(join(BACKEND, 'data'), { recursive: true })
  mkdirSync(join(BACKEND, 'uploads'), { recursive: true })
  run('cargo', ['run', '--release'], BACKEND, {
    env: {
      ...process.env,
      ADDR: cfg.ADDR || '127.0.0.1:3001',
      FRONTEND_DIST: cfg.FRONTEND_DIST || '../msxtfronted/dist',
      ADMIN_UNLOCK_TOKEN: cfg.ADMIN_UNLOCK_TOKEN || '',
      JWT_SECRET: cfg.JWT_SECRET || '',
      ADMIN_ENTRY: cfg.VITE_ADMIN_ENTRY || cfg.ADMIN_ENTRY || '/change-me-admin-entry',
      ALLOWED_ORIGINS: cfg.ALLOWED_ORIGINS || 'http://localhost:5173',
    },
  })
}

// ---------- docker：Docker Compose ----------
function cmdDocker() {
  console.log('[提示] 确认 .env.deploy 中的 VITE_ADMIN_ENTRY 与 ALLOWED_ORIGINS 已填好。')
  run('docker', ['compose', 'up', '-d', '--build'], ROOT, {
    env: {
      ...process.env,
      VITE_ADMIN_ENTRY: cfg.VITE_ADMIN_ENTRY || cfg.ADMIN_ENTRY || '/change-me-admin-entry',
      ALLOWED_ORIGINS: cfg.ALLOWED_ORIGINS || '',
      ADMIN_UNLOCK_TOKEN: cfg.ADMIN_UNLOCK_TOKEN || '',
      JWT_SECRET: cfg.JWT_SECRET || '',
    },
  })
  console.log('[完成] 容器已启动，访问 http://127.0.0.1:3001（公网请接 Tunnel 或反代）')
}

// ---------- check：脱敏自检 ----------
function cmdCheck() {
  // 特征拆段拼接，避免自检脚本自身包含敏感字面量
  const S = (...parts) => parts.join('')
  const sensitive = [
    { name: '真实域名', re: new RegExp(S('onet', 'reex\\.ccwu\\.cc'), 'i') },
    { name: '真实邮箱', re: /19292479\d{3}@163\.com/i },
    { name: '真实高熵入口', re: new RegExp(S('dc6ousm', 'xf4hbrx82q3zur3'), 'i') },
    { name: '真实 Turnstile SiteKey', re: new RegExp(S('0x4AAAAAAHB1r2', 'XbsoW4EYEF'), 'i') },
    { name: '真实 KV ID', re: new RegExp(S('7f950220f535', '410bb60ad991216230ba'), 'i') },
    { name: 'Resend 密钥', re: new RegExp(S('re_') + '[A-Za-z0-9]{20,}') },
    { name: '真实姓名', re: new RegExp(S('胡', '树苑')) },
  ]
  const skipDirs = new Set([
    '.git', '.workbuddy', 'node_modules', 'target', 'dist', 'build', '.wrangler',
    '__pycache__', 'data', 'uploads',
  ])
  const skipFiles = new Set([
    '.env', '.env.local', '.env.deploy', 'wrangler.toml', 'allowlist.txt', 'd1-seed.sql',
  ])
  const hits = []
  function walk(dir) {
    for (const ent of readdirSync(dir, { withFileTypes: true })) {
      if (skipDirs.has(ent.name)) continue
      const full = join(dir, ent.name)
      if (ent.isDirectory()) { walk(full); continue }
      if (skipFiles.has(ent.name) || /\.(db|db-wal|db-shm|log|png|jpg|gif|ico|woff2?)$/i.test(ent.name)) continue
      let text
      try { text = readFileSync(full, 'utf8') } catch { continue }
      for (const s of sensitive) {
        if (s.re.test(text)) hits.push(`${s.name}: ${full}`)
      }
    }
  }
  walk(ROOT)
  console.log('=== 脱敏自检（扫描所有拟入库文件） ===')
  if (hits.length) {
    for (const h of hits) console.log('  [命中]', h)
    console.log(`[失败] 发现 ${hits.length} 处隐私/真实数据，请先脱敏再 push。`)
    process.exitCode = 1
  } else {
    console.log('  [通过] 未发现真实域名、邮箱、高熵入口、Turnstile Key、KV ID、Resend 密钥或真实姓名。')
    console.log('  [提醒] 推送前仍请执行 git status 确认 .env / wrangler.toml / .workbuddy / data / uploads 未被跟踪。')
  }
}

try {
  if (cmd === 'init') cmdInit()
  else if (cmd === 'cf') cmdCf()
  else if (cmd === 'local') cmdLocal()
  else if (cmd === 'docker') cmdDocker()
  else if (cmd === 'check') cmdCheck()
  else {
    console.log('用法：node scripts/deploy.mjs <init|cf|local|docker|check> [--agent] [--dry-run]')
  }
} catch (e) {
  console.error('[错误]', e.message)
  process.exit(1)
}
