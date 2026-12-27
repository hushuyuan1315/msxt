# 码上星途（MSXT）

> 一款为**单人长期运营**设计的极简个人博客系统
>
> 源码仓库：[GitHub](https://github.com/hushuyuan1315/msxt) · [Gitee](https://gitee.com/onetree1314/msxt)

基于 Rust + Vue 3.6 Vapor 构建，支持本机、Docker、独立服务器，也可**在免费额度内运行于 Cloudflare 全 Serverless（Worker + D1 + KV + Static Assets）**。全 Safe Rust，公开内容优先使用静态快照。

## ✨ 特性亮点

- **全 Safe Rust**：`#![forbid(unsafe_code)]`，SQL 全参数化 + 排序白名单
- **极致省请求**：静态资源命中时不执行 Worker。匿名首次访问通常还会请求快照更新和访客统计，文章页另取评论
- **单人独享后台**：高熵入口、旧管理路径边缘 404、图形/滑块/Turnstile 验证码、5 次错锁 5 小时 / 7 次硬锁、公网无 unlock 路由
- **写作体验**：CodeMirror 6 + TipTap 双模式编辑器、文章模板、真置顶与精选、5 种高亮块、KaTeX、Mermaid、代码高亮、216px 目录联动
- **实时评论**：楼中楼、Markdown 预览、表情与点赞，直连数据库 + 自适应轮询，不受静态快照影响
- **文件传输**：动态分片、断点续传、SHA-256 双重校验、Range 并行下载；Cloudflare 版图片存 R2，本地版存入磁盘
- **免费额度保护**：R2 操作前预留预算，超过阈值返回 507。开通 R2 后请先[初始化并核对账本](docs/deployment.md#r2-budget)，费用以云端账单为准
- **一键 / Agent 部署**：非交互脚本 + 自动脱敏自检

## 🛠️ 技术栈

- **后端**：Rust stable、Axum 0.8、rusqlite(WAL)；Cloudflare Worker-rs（WASM）
- **存储**：SQLite / D1 + KV + Static Assets + R2（Cloudflare 版）
- **前端**：Vue 3.6-rc Vapor、Vite 8、TypeScript、CodeMirror 6、TipTap、KaTeX、Mermaid
- **邮件 / 人机验证**：Resend HTTP API、Cloudflare Turnstile

## 🚀 快速开始

### 1. 环境准备

Node.js 22+、Rust stable；部署 Cloudflare 版另需 `npx wrangler login`。

### 2. 初始化并一键启动

```bash
# 生成高熵后台入口、JWT_SECRET、本机私有配置（不入库）
node scripts/deploy.mjs init

# Cloudflare 全 Serverless 部署（R2 默认必开，见部署文档第 8 步）
node scripts/deploy.mjs cf

# 或：本地包运行 / Docker Compose
node scripts/deploy.mjs local
node scripts/deploy.mjs docker
```

任意命令支持 `--agent`（缺配置直接报错、不交互）与 `--dry-run`（只预演）；密钥只经 stdin 传给 Wrangler，绝不打印。

### 3. 首次登录

本地 / Docker 版直接复制启动日志打印的「后台登录地址」；Cloudflare 版访问 `https://你的域名/<ADMIN_ENTRY>/login`。用 `admin / admin123` 登录并**立即改密**，发布文章或修改设置后点后台右上角 **「↻ 发布公开快照」**，约 60 秒内匿名端生效。

## 📦 部署

| 方案 | 场景 | 对象存储 |
| --- | --- | --- |
| 本地部署 | 最快体验、开发 | 本地 `uploads/` |
| Docker 部署 | 一条命令起服务 | 本地 `uploads/` |
| Cloudflare 部署 | 无服务器、全球 CDN | R2（需开通） |

从注册邮箱、免费域名、Cloudflare、R2、Resend 到上线验证，一步一步见 [部署指南](docs/deployment.md)；部署完怎么用见 [使用文档](使用文档.md)。

## 📖 更多文档

- [使用文档](使用文档.md) — 首次登录改密、写文章、传图片、发快照、评论审核、账号安全、备份与排错
- [部署指南](docs/deployment.md) — 零基础从注册账号到上线的完整宝宝教程（含本地/Docker、SMTP、登录解锁、R2 账本）
- [架构设计与业务流转](docs/architecture.md) — 三端代码库、单一真源、静态优先、功能清单、目录结构、测试命令
- [省请求核算与私有配置](docs/security.md) — 免费额度用量估算与不入库文件

## 🤝 贡献

欢迎提交 Issue 或 Pull Request。推送前请先运行 `node scripts/deploy.mjs check` 确认无真实数据残留。

### 致谢

本项目的部分页面版式、样式与实现源自以下两位作者的开源项目，感谢他们的分享：

- **博客页面参考**：[LC044](https://github.com/LC044) 的 [TimelessTales](https://github.com/LC044/TimelessTales)（MIT，一个极简的个人主页）
- **博客风格与版式实现**：[Mereithhh](https://github.com/Mereithhh) 的 [VanBlog](https://github.com/Mereithhh/vanblog)（GPL-3.0，后台、编辑器、详情页、评论与目录等页面样式按其版式实现，本项目以 GPL-3.0 同协议共享）

## 📄 许可证

[GNU General Public License v3.0](LICENSE)
