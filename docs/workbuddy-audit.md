# 码上星途 · Codex 修改独立代码审核报告

审核范围：`docs/workbuddy-review.md` 所列 10 项修改，以实际源码为准，未访问生产数据、未部署、未修改源码。
审核日期：2026-12-26。

## 结论

**核心方向正确，未发现会导致超额扣费或绕过登录锁定的致命缺陷；可以进入「隔离 D1 + 独立测试桶」验收后再上线，但不建议直接发生产。**

- `reserve.sql` 单语句条件 UPSERT + RETURNING 实现了原子预留，并发竞争、跨月存储、D1 失败即停都成立。
- 账号维度登录锁定、评论区可见性门控、JWT 密钥强校验均按审核单落地。
- 发现 **1 处中等问题（A 类删除操作漏计）**、**4 处低风险/文案与清理问题**，以及 **2 项必须在真实 D1 验收的兼容性前提**。
- 本地复验全部通过：Python 6/6、Rust 6/6、WASM release 检查、前端类型检查与构建、脱敏自检。

---

## 一、逐项复核

### 1. R2 额度预留（`quota.rs`、`reserve.sql`）
- `reserve()` 先检查 `bucket.is_none()` 返回 400，再用单条 `WITH ... INSERT ... ON CONFLICT ... RETURNING` 检查并预留 storage / class_a / class_b；任一资源不满足则整条语句不写任何行，返回空结果 → 507，并触发每小时最多一封拒绝告警。D1 报错时 `map_err` 直接返回 500，不调用 R2（fail-closed）。
- 阈值为十进制 8/9 GB、80/90 万 A、800/900 万 B，均低于免费上限；`used()` 对 `delta != 0` 的每一项校验返回行存在且 `value >= delta`，防止 D1 返回不完整时继续访问 R2。
- **D1 类型细节（已核实，非缺陷）**：`d1.rs::big_int()` 把所有数字绑定为 `JsValue::from_f64`， Cloudflare D1 文档明确 JS Number 存为 SQLite `REAL`；但 `schema.sql` 中 `quota_counters.value` 是 `INTEGER`（非 STRICT），SQLite 的 INTEGER affinity 会把无小数且可精确表示的 REAL（最大 9e9，远小于 2^53）转回 INTEGER，因此 `reserve.sql` 的 `typeof(used) <> 'integer'` 在现行表结构下成立。若将来改为 STRICT 表或计数超过 2^53，此判断会误拒，需在隔离 D1 实测确认。
- **注意**：`reserve()` 每次成功都会在 D1 写 1～3 行；`maybe_warn()` 达到阈值后还会额外执行 `INSERT OR IGNORE` 告警标志。按个人博客流量远低于 D1 每天 10 万行写，但应在真实流量下核算。

### 2. 并发一致性
- 单条 SQL 在 SQLite/D1 内原子执行，并发 `reserve` 串行化，无法超卖。本地 `test_competing_writers` 16 线程争抢最后 1 字节，恰好 1 个成功；因 INTEGER affinity，该测试确实在检验预算边界，而非被类型判断误拦。
- `release.sql` 在同一语句内读 `value` 并写回 `remaining`，相对其他写语句原子；`released:{version}` 存在即跳过，重复释放幂等。
- `upload_complete` 预先一次性预留全部 `total_chunks` 次 B 类读取，若中途缺分片会保守高估（不会低估），审核单已如实说明。

### 3. 跨月存储与账本核对（`quota_audit.py`、`quota_status`）
- storage 使用固定键 `storage`（不按月重置），A/B 使用 UTC `YYYY-MM` 键按月重置；`quota_status()` 返回 `protected`、`audited`、`mail_alerts` 与三项百分比，后台提示同步更新。
- `quota_audit.py` 只生成 SQL、不连 Cloudflare；`--write-sql` 用 `WHERE strftime('%Y-%m','now')=month` 防旧 SQL 重放，storage 覆盖为核实值，A/B 用 `MAX(value, excluded.value)` 只增不减；月份经 `strptime` 严格校验后拼入 SQL，无注入面。
- **上线阻断项**：生产 D1 只有旧的 `YYYY-MM:storage` 键，升级后 `storage` 缺失 → 任何 `bytes > 0` 的预留返回 507（预算内读取仍可用）。启用 R2 时必须先按 `docs/deployment.md#r2-budget` 核对并初始化；否则上传与「存储连通性测试」都会失败。

### 4. 失败回收与操作计数（`transfer.rs`）
- `put_budgeted()` 在 `put` 返回 `None` 时用唯一 `cancel:{uuid}` 标记退还字节，A 类已尝试次数不退；网络异常/超时保留预留供对账，保守高估。
- `upload_complete` 在最终对象与会话都持久化后才删分片，按对象 `version()` 去重释放；`upload_abort` 按实际删除对象释放。

**发现的中等问题**：以下 4 处调用了 `bucket.delete()`（A 类操作）却没有对应 `reserve(..., a=1, ...)`，与审核单「删除…都计入」的说法不完全一致：
| 位置 | 已预留 | 漏计 |
| --- | --- | --- |
| `delete_media()` L392–394 | 1 次 B（`get`） | 1 次 A（`delete`） |
| `upload_abort()` L304–308 | 1 次 A（`list`） | 每个对象的 `delete` |
| `upload_complete()` L258/272/283 | `total_chunks` 次 B + 1 次 A（最终 `put`） | 每个分片的 `delete` |
| `test_storage()` L511–520 | 1 次 A + 1 次 B + 2 字节 | 1 次 A（`delete`） |

单人博客删除频次低，实际风险很小且方向是「低估少量 A 类」，但建议补齐，避免账本与调用数持续偏离。另：`upload_chunk` 重复上传同一分片会重复预留字节（保守高估）；`released:{version}` 标记无 TTL/清理，D1 行数单调增长。

### 5. 登录锁定（`lock_failure.sql`、`security.rs`、`admin.rs`）
- 单条 `INSERT ... SELECT ... UNION ALL ... ON CONFLICT DO UPDATE` 同时累加 `login:ip:{ip}:user:{username}` 与 `account:{username}`；第 5、6 次临时锁 5 小时（`+18000` 秒），第 7 次硬锁。
- `login()` 把 `check_lock` 放在图形验证码与 Turnstile 之前；`send_email_code` / `login_by_email` 也检查账号维度锁，密码错误导致的硬锁无法用邮箱登录绕过；邮件验证码错误同样计入账号锁。临时锁期间被拒请求不再累加。密码登录成功清除对应 IP+账号和账号维度记录；邮箱登录成功刻意不清账号锁。逻辑成立。
- `lock_failure.sql` 的多行 UPSERT 与 `?3` 整数时间戳在 D1/SQLite 语法上可行，仍建议在隔离 D1 实测一次。

### 6. 评论轮询（`BlogPostView.vue`）
- 首次加载保留 `api.post` + `api.postComments`；轮询受 `IntersectionObserver(#waline)`、`document.hidden` 与 `VITE_STATIC_SNAPSHOT` 三重门控，写作时 8 秒、普通 20 秒；隐藏时停表，回到前台且可见时立即刷新一次。
- `loadPost()` 与 `onUnmounted()` 断开旧 observer 并停表，`revision` 防旧文章评论串入；`commentsSig` 按 `id:like_count:status` 去重，无变化不重渲染。
- **低风险竞态**：`revision` 由 `loadPost()` 与 `refreshComments()` 共用；若在 `loadPost()` 进行中触发 `visibilitychange` → `refreshComments()`，会使正在进行的文章加载结果被丢弃。可给文章加载与评论刷新各用独立 revision。

### 7. JWT 密钥与部署脚本
- `security.rs::valid_secret()` 拒绝空值、短值与旧开发默认值 `msxt-dev-insecure-secret-change-me`，`AppState::from_env` 失败时所有动态请求返回 500（静态资源因 `run_worker_first=false` 不受影响）；`deploy.mjs` 同步校验 ≥32 字节。两处口径分别为「字符数」与「字节数」，UTF-8 下 Worker 不更弱，无安全风险。
- 更换密钥会使已有令牌失效，审核单已提示先核对 Secret 再发版。

---

## 二、其他发现（言论准确性）

`msxtworker/src/waf.rs:72` 的告警邮件文案仍是「请求在边缘被直接拒绝，未触发 R2/数据库写入，无额外费用」，但 `check_probe()` 实际会向 D1 `quota_counters` 写一条计数并消耗 1 次 Worker 请求。`lib.rs:119/124` 的注释已更正为「已调用 Worker」「会消耗 Worker 和 D1 额度」，邮件文案未同步。建议改成「未写入博客内容、未触发 R2 操作，仍在免费额度内」。

---

## 三、本地复验结果

| 命令 | 结果 |
| --- | --- |
| `python -B msxtworker/scripts/test_budget.py -v` | 6/6 通过 |
| `cargo test --offline --manifest-path msxtworker/Cargo.toml` | 6/6 通过，0 warning |
| `cargo check --offline --release --target wasm32-unknown-unknown --manifest-path msxtworker/Cargo.toml` | 通过 |
| `npx vue-tsc --noEmit` + `npm run build -- --outDir <临时目录>` | 通过（仅既有 >500 kB 分包提示） |
| `node --check scripts/deploy.mjs` / `node scripts/deploy.mjs check` | 通过，0 处敏感数据命中 |

另用 SQLite 复现「D1 JS Number→REAL 绑定 + INTEGER affinity」场景：连续两次 1 字节预留均成功且 `typeof(value)='integer'`，确认 `typeof` 守卫在现行表结构下不会误拒。

---

## 四、上线前验收清单（隔离 D1 + 独立测试桶，不可跳过）

1. 隔离 D1 执行 `reserve.sql`：验证 `WITH MATERIALIZED`、多行 `VALUES(?)`、`UPSERT RETURNING` 与 `state.db.all()` 返回类型；9,000,000,000 不截断；9,000,000,000 时再申请 1 字节被拒且 A/存储不变。
2. 模拟 D1 失败，确认不发出任何 R2 请求。
3. 测试桶核对普通下载（1 B）、Range（2 B）、秒传（1 B）、列表（1 A）、删除（1 B + 1 A）、探针（1 A + 1 B）与预留差额。
4. 重复分片、超时、删除失败、合并后清理失败，核查高估与 `released:` 标记增长。
5. 验证 JWT_SECRET 缺失/过短/旧默认值时动态请求失败、替换后登录与令牌正常。
6. 测试密码错 5/6/7 次、不同 IP 累计、邮箱验证码错误共享账号锁、临时锁到期与带外解锁。
7. 浏览器观察匿名首页 `snapshot-live` + `track`、文章评论，以及离开评论区/切后台/切文章/卸载后的网络请求，确认无持续轮询与旧文章评论串入。
8. 启用 R2 前按 `docs/deployment.md#r2-budget` 核对实际存储/A/B 用量并初始化账本；核对 Cloudflare 控制台账期、Standard 存储类型与其他桶/外部操作，实际费用以云端账单为准。

---

## 五、修复与上线记录（2026-12-26）

审核发现的问题已全部修复并部署到 Cloudflare：

- `transfer.rs`：`delete_media` 预留 1 A + 1 B；`upload_abort` 除 list 外按对象数预留 delete（A）；`upload_complete` 按分片数一次性预留 delete（A）；`test_storage` 补探测文件 delete（A）。预留失败即 fail-closed，分片/对象保留待续传或对账。
- `waf.rs`：告警邮件改为「未写入博客内容、未触发 R2 操作；仅消耗少量 Worker/D1 免费额度」。
- `BlogPostView.vue`：文章加载与评论刷新的 revision 分离，切换文章时主动作废旧评论请求。
- `released:{version}` 标记保留不清理：个人博客量级下清理本身会增加 D1 写入与 R2 操作，弊大于利。

上线前实测：R2 桶 0 对象 / 0 字节，`media_index` 0 行，按 `quota_audit.py --write-sql` 初始化 `storage=0`、当月 A/B 与 `audit:` 标记；JWT_SECRET 64 字节高熵且非默认值，未重置线上 Secret（旧登录令牌继续有效）。

复验：Worker Rust 6/6、WASM release check、Python 预算 6/6、前端 `vue-tsc` + 生产构建、脱敏自检全部通过；线上首页/文章页/后台登录页（导航请求）200、验证码与安全状态 200、WAF 探针 403，当前版本 100% 生效。

---

## 六、本地 / Docker 副本复刻验证（主库代码冻结）

按用户要求，主库源码不再改动；仅在 `Desktop\test\{Local,docker,CF}\msxt` 三个隔离副本中复刻主库最新代码，并保留副本里已验证的本地修复：

- 副本保留的 5 处本地真问题修复（相对主库）：`msxtbackend/src/main.rs`（存在 `.env` 才加载、挂载 `<ADMIN_ENTRY>/api` 与 `/api` 双路由、启动日志直接打印后台登录地址）、`scripts/deploy.mjs`（首次自动 `npm ci`、传递 `ADMIN_ENTRY`、JWT 强度校验）、`Dockerfile` / `docker-compose.yml`（容器内监听 `0.0.0.0` 供端口转发，宿主机仅发布回环）、`msxtbackend/.env.example`（入口说明）。CF 副本与主库代码完全一致。
- 这些修复已在 `Local` 与 `docker` 副本验证通过；实测确认主库未合入时无法按部署文档完成本地/Docker 部署，因此已在第七节合回主库。
- `Local` 副本按 [部署指南](deployment.md) 执行 `init` → `local` 实测：前端类型检查与生产构建通过、后端 release 编译 0 warning、启动日志直接打印后台登录地址且无 `.env` 警告；首页与后台登录页 200、`<ADMIN_ENTRY>/api/auth/captcha` 返回含 SVG 的 JSON、`security/status` 如实显示 `mail=false`、`3002/api/admin/unlock` POST 解锁成功而浏览器 GET 为 405。
- 文档同步：主库 `docs/*.md` 与 `README.md` 已复刻到三个副本；本节的复刻与实测记录同样同步。

---

## 七、本地修复合回主库与「按文档从零部署」实测

用户要求：开源使用者拿主库代码按 [部署指南](deployment.md) 必须能成功部署（含 Docker）。据此实测并从 `test\Local\msxt` 合回 5 个文件的真问题修复到主库。

**合回前实测（干净复刻主库，`init` → `local`）**：直接失败在 `'vue-tsc' 不是内部或外部命令`（全新 clone 无 `node_modules`，主库 `deploy.mjs` 未自动 `npm ci`）。此外源码核对还有两处必现故障：`main.rs` 只挂 `/api` 而前端管理请求走 `<ADMIN_ENTRY>/api`（验证码/安全状态/登录落到 SPA index.html）、`Dockerfile` 与 `docker-compose.yml` 容器内监听 `127.0.0.1:3001`（docker-proxy 无法转发）。

**合回文件**：`msxtbackend/src/main.rs`、`scripts/deploy.mjs`、`Dockerfile`、`docker-compose.yml`、`msxtbackend/.env.example`；文档 `README.md`、`docs/deployment.md` 同步为「启动日志直接打印后台登录地址」。主库其余代码未动，也未触碰线上 Cloudflare 环境。

**合回后实测（重新干净复刻主库，严格照部署文档执行）**：

| 方案 | 结果 |
| --- | --- |
| 本地 `init` → `local` | 自动 `npm ci`（261 包）→ `vue-tsc` + Vite 构建通过 → 后端 release 编译 0 warning → 启动日志打印后台地址；首页/后台 200、`<ADMIN_ENTRY>/api/auth/captcha` 返回图片、`security/status` 正常、`3002` POST 解锁 `{"ok":true,"cleared":0}`、旧管理路径 403 |
| Docker `init` → `docker` | 镜像构建与容器启动成功（`127.0.0.1:3001->3001/tcp`）、日志打印后台地址；首页/后台 200、验证码与安全状态正常、容器内 `3002` 解锁成功 |

验证用容器与临时目录已清理；`node scripts/deploy.mjs check` 脱敏自检通过，后端 `cargo check` + 17/17 测试通过。

---

## 八、零基础文档重写与线上彻底删除重建

按用户要求重写 [部署指南](deployment.md)（从邮箱选择、DNSHE 免费域名、Cloudflare 注册与 NS 托管、R2 订阅与 Standard 桶、Resend API Key、装环境到第 14 步验证上线，全程分步宝宝教程；不再写「无 R2」方案）并新增 [使用文档](使用文档.md)（首次登录改密、写作与粘贴图片、发布公开快照、评论、安全解锁、R2 对账、备份与排错）。

**线上彻底删除**：先导出 D1 备份到本机 `.workbuddy/backups/d1-before-redeploy-2026-12-26.sql`（33 KB），随后删除 Worker `msxt-blog`、D1 `msxt-blog`、KV `SECURITY_KV`、R2 桶 `msxt-media`，四项列表均确认清空。

**严格照新文档从零重建时发现并修复 3 个真 Bug（`scripts/deploy.mjs`）**：
1. Wrangler 4.x 不再支持 `d1 create --json` / `kv namespace create --json`，导致自动创建的资源 ID 无法解析并回写 `wrangler.toml`（占位符触发 7400 错误）。改为兼容文本输出提取 `database_id` / `id`，并以账号级 `d1 list` / `kv namespace list` 兜底；R2 桶已存在时跳过创建。
2. 全新 D1 由 `schema.sql` 已建好 `pinned` 列，脚本又执行老库迁移 `0001_add_pinned.sql` 报 `duplicate column name: pinned`。改为先查询 `PRAGMA table_info(posts)`，列已存在则跳过，兼顾新库与老库升级。
3. Windows 下 `runCapture` 拼接 shell 命令未给含空格参数加引号，导致 `PRAGMA table_info(posts)` 被拆分、检测失效。改为自动给含空格参数加引号。

**重建后实测（Version ID `78d55dc5-f06d-42f5-ae56-71e59d656e5f`，100% 生效）**：按文档第 8 步生成新入口/JWT/R2 绑定 → 第 10 步自动建 D1/KV/R2、按 `schema.sql` 初始化表、写 Secrets、构建并部署 → 第 11 步初始化 R2 账本（返回 4 行）→ 第 13 步验证：首页 200、后台登录页 200、`/api/health` 200、`/api/snapshot-live` 204（全新空库）、高熵入口验证码返回图片、安全状态正常、登录接口 Origin 与验证码守卫正常、WAF 探针 403、R2 桶 put/get/delete 全通过。

注意：Worker 删除时其 Secrets 一并消失，本机无旧 Resend `MAIL_API_TOKEN` 与 `TURNSTILE_SECRET` 备份；本次重建后邮箱验证码/告警与 Turnstile 暂未开启，账号密码 + 图形/滑块登录照常可用，按部署文档第 6、12 步重新填密钥并重跑 `cf` 即可恢复。

**后续精简与实测修正**：按用户要求，D1 初始化只保留 `msxtworker/schema.sql`（已含 `pinned` 列），移除 `migrations/0001_add_pinned.sql` 与本地旧种子 `d1-seed.sql`（备份于 `.workbuddy/backups/removed-sql/`）；`scripts/deploy.mjs` 删除迁移循环，默认启用 R2，去掉「无 R2」措辞。线上实测发现全新 Worker D1 无 `users` 记录导致 `admin/admin123` 报「用户名或密码错误」，在 `schema.sql` 末尾追加幂等初始管理员（Worker 低参数 Argon2id 哈希、`must_change_password = 1`）；部署文档补回第 12 步 WAF/IP 白名单与 Turnstile 恢复流程，并修正 DNSHE 有效期与步骤编号。
