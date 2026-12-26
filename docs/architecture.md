# 架构设计与业务流转

## 三套代码库，一套业务模型

| 目录 | 角色 | 技术栈 | 存储 |
| --- | --- | --- | --- |
| `msxtbackend/` | 本地 / Docker / 独立服务器后端 | Rust + Axum 0.8 + rusqlite(WAL) | 本地 SQLite + `uploads/` 磁盘；可选 SigV4 直连 R2 |
| `msxtfronted/` | 前台 + 后台 + 编辑器 | Vue 3.6-rc Vapor、Vite 8、TypeScript | 构建期快照 `public/data/bootstrap.json` |
| `msxtworker/` | Cloudflare 全 Serverless 后端 | Rust `worker 0.9` 编译 WASM + axum | D1 + KV + Static Assets + 可选 R2 |

三端共用一致的公开数据契约（文章、分类、标签、归档、统计、项目、联系方式、站点设置、评论）和表结构（`msxtworker/schema.sql` 与 `msxtbackend/src/db.rs` 保持一致），数据可从本地 SQLite 导出为 D1 种子（`msxtworker/scripts/export_d1_seed.py`）。

## 核心设计取舍

1. **单一真源 + 只读镜像**  
   D1 / SQLite 是唯一可写数据源。后台所有修改只写数据库；匿名访客读的是「静态快照 `bootstrap.json`」或「管理员点发布后写进 KV 的公开快照」，只读、整体替换、可随时重建，不存在双写冲突。
2. **静态优先，压榨免费额度**  
   `wrangler.toml` 中 `run_worker_first = false`，所有 HTML/JS/CSS/图片与 `/data/bootstrap.json` 由 Static Assets 直接返回，**不消耗 Workers 10 万请求/天额度**。
3. **公开面与管理面物理分离**  
   公开 `/api/*` 只提供只读浏览、评论、点赞；所有认证与管理 API 全部挂在 `ADMIN_ENTRY/api/*`。旧 `/api/auth/*`、`/api/admin/*`、`/api/settings` 在 Worker 入口直接 404，0 次数据库/KV 调用。
4. **存储可插拔，未绑定 R2 不宕机**  
   Worker 的 `env.bucket("BUCKET")` 是可选绑定。未开 R2 时 Worker 正常启动，公开浏览、搜索、评论、登录、内容管理全部可用，仅媒体上传/下载返回友好提示，不会 500 或整站不可用。

## 架构与数据流转

```mermaid
flowchart LR
  subgraph 访客[匿名访客]
    B[浏览器]
  end
  subgraph 边缘[Cloudflare 边缘]
    SA[Static Assets<br/>HTML/JS/CSS + bootstrap.json]
    W[Worker WASM<br/>公开 API + 高熵管理 API]
    KV[KV<br/>public:snapshot + 验证码冷却]
    D1[(D1<br/>唯一真源)]
    R2[(R2 可选<br/>媒体文件)]
  end
  subgraph 管理[博主本人]
    AD[后台<br/>ADMIN_ENTRY]
  end

  B -->|0 次 Worker 请求| SA
  B -->|/api/snapshot-live 60s 缓存| W
  B -->|评论实时 GET + 自适应轮询| W
  B -->|可选 /api/media/file| W
  AD -->|JWT + 高熵入口| W
  W --> D1
  W --> KV
  W -.->|仅启用 R2 时| R2
  AD -->|点「发布公开快照」| W
```

## 功能清单

### 前台阅读
- 首页：可后台编辑的大标题、徽章、作者卡、快捷入口、联系方式；简约风格
- 文章列表 / 详情 / 分类 / 标签 / 时间轴 / 搜索 / 关于 / 项目展示
- 真置顶 `pinned` 与精选 `featured` 解耦，全端统一排序 `pinned → featured → 发布时间 → id`
- 右侧 216px 文章目录（滚动进度与章节高亮联动）、上一篇/下一篇、明暗主题

### 内容渲染
- Markdown（marked 18 + DOMPurify 白名单）、代码高亮（highlight.js）、代码行号与一键复制
- KaTeX 行内 `$...$` / 块级 `$$...$$` 公式与 mhchem 化学方程式
- Mermaid 按需加载、5 种高亮块（Callout）与自定义标题、脚注、标题 `[#]` 锚点、图片放大
- 评论区楼中楼、最新/最热排序、Markdown 预览、表情选择器、设备标识、评论点赞；**评论实时直连 D1 + 自适应轮询（可见时 8s/20s），不受静态快照影响**

### 写作与后台
- 双模式编辑器：CodeMirror 6（源码）+ TipTap（富文本），源码/分栏/预览/专注四视图，26 个工具栏按钮、56 个表情、斜杠命令、同步滚动
- 文章模板、分类父子层级与排序隐藏、站点设置、联系方式（text/link/image）、项目卡片、KV 与访问统计概览
- 文件管理：图片/MP4/PDF/ZIP/DOCX/XLSX/PPTX 等上传、预览、复制 URL、未引用扫描与**勾选批量删除**（未勾选则删除全部未引用）
- 后台「↻ 发布公开快照」按钮：一键把 D1 当前公开数据整份写入 KV，无需命令行

### 文件传输引擎
- 动态分片 256 KiB～8 MiB，单文件请求 ≤ 48；并行连接 1～6 条按实测吞吐自适应；小文件单次直传
- 逐片 `X-Chunk-Sha256` + 合并后全文件 SHA-256 双重校验；内容寻址秒传去重；断点续传 `init / status / chunk / complete / abort`
- 下载支持 206 Range / 后缀 Range / ETag 304 / immutable 缓存 / >4 MiB 多连接并行与完整性校验

### 安全与防刷
- 首次启动自动创建 `admin / admin123`，首登强制改密；邮箱绑定后才可邮箱登录
- 点阵 SVG 图形验证码 + Canvas 滑块拼图 + 可选 Cloudflare Turnstile
- 无状态 HMAC-SHA256 自包含验证码令牌（**0 次 KV 读写**）；5 次错锁 5 小时、7 次硬锁，账号维度锁定
- 高熵后台入口 + 旧路径边缘 404 + Origin 白名单 + `X-MSXT-Client: web` + 扫描器 WAF 拦截与邮件告警
- 公网**不存在任何 unlock 路由**：本地版解锁仅监听 `127.0.0.1:3002` 回环端口；CF 版通过本机 `scripts/unlock.py`（强制真终端 + 随机挑战码，拒绝管道/agent 调用）带外执行 D1 解锁
- R2 免费额度硬闸门：跨月保留存储，按 UTC 月统计 A/B 类操作，原子预留失败时停止对应操作，超预算返回 507

## 业务是怎么流转的

### 首次初始化
1. 启动后端 → 建表迁移 → 若 `users` 为空，创建初始管理员（默认 `admin / admin123`）。
2. 你通过高熵入口进入后台 → 弹出不可关闭的强制改密窗口 → 改密（此后初始密码失效）→ 可选在「账号安全」绑定邮箱。
3. 在后台「站点设置」改标题、作者、联系方式、存储方式。

### 写一篇并发布
编辑器写作（可拖入图片/附件）→ 媒体经分片上传到当前存储后端 → 文章存 SQLite/D1（草稿或已发布，可勾「置顶」「精选」、选模板与分类）→ 确认全部改完后点右上角 **「↻ 发布公开快照」** → D1 完整公开数据一次性写入 KV `public:snapshot`（原子替换，不会半新半旧）→ 匿名访客下次加载时可拉取新内容，受浏览器缓存和 KV 同步延迟影响。

> 一致性说明：D1 是单一真源，快照是只读镜像，不存在分叉；这是「最终一致」，不是强一致，代价换来几乎 0 的公开请求消耗。

### 匿名访客浏览
1. 首页/列表/文章正文/分类/设置/联系方式 → 正文等数据优先命中构建期 `bootstrap.json` 与内存快照，**命中时这部分数据无需调用 Worker**。访客统计成功后同一浏览器 24 小时内跳过。
2. 冷启动发 1 次轻量 `GET /api/snapshot-live`（只读 KV、不查 D1，浏览器缓存 60 秒），若发现管理员发布过更新则替换内存快照。
3. 文章页评论绕过快照直连 D1（`Cache-Control: no-store`）+ 自适应轮询；评论区与标签页同时可见时每 8～20 秒刷新，隐藏时暂停，切回前台且评论区可见时立即刷新。
4. 访问统计 `POST /api/track` 每浏览器每天最多 1 次。

### 登录与安全风控
高熵入口 → 图形/滑块验证码（自包含令牌，0 KV）→ Turnstile（可选）→ `check_lock` 前置 → 密码比对 → 失败计数，5 次锁 5 小时 / 7 次硬锁 → 成功后签发 JWT。邮箱验证码走 Resend HTTP API，只写 KV 低频验证码与冷却。

### 存储与传输
- **本地模式（`local`）**：文件落盘 `uploads/`，`/api/media/file` 支持 Range/ETag 流式读取，前端并行下载校验。
- **R2 模式**：Worker 绑定 `BUCKET` 直读直写；可选 `r2_public_base_url` 让图片直连公共域，或套 `/cdn-cgi/image/...` 免费图片变换（`onerror=redirect` 回退原图）。

## 目录结构

```
.
├── README.md                       # 项目概览
├── docs/                           # 架构、部署、安全、开发账本
├── Dockerfile / docker-compose.yml # Docker 部署
├── scripts/deploy.mjs              # 一键 / Agent 部署与脱敏自检
├── msxtbackend/                    # Axum + SQLite 本地后端
│   ├── .env.example
│   └── src/{db,models,security,handlers}
├── msxtfronted/                    # Vue 3.6 Vapor 前台 + 后台
│   ├── public/data/bootstrap.json  # 脱敏示例快照
│   └── src/{api,components,views,utils}
└── msxtworker/                     # Cloudflare Worker (Rust WASM)
    ├── wrangler.toml.example
    ├── schema.sql                      # 唯一 D1 初始化脚本（幂等，含 pinned 列）
    └── scripts/{apply_waf,setup_mail,unlock,reset_admin,export_d1_seed}
```

## 测试与校验

```bash
cd msxtbackend && cargo test        # 17 tests
cd msxtworker && cargo test         # 5 tests（SQL 参数化、WAF、额度阈值、JWT）
cd msxtworker && npx wrangler deploy --dry-run
cd msxtfronted && npm run build
node scripts/deploy.mjs check
```
