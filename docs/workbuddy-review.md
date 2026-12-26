# 码上星途 · Cloudflare 额度、安全与请求优化审核单

本次只修改工作区源码与文档，未部署、未访问生产数据或修改线上配置。当前目录没有 Git 元数据，以下按文件和函数列出复核入口。独立 Axum 后端未改动。

## 上线前必读

- Worker 需要随机 JWT_SECRET，去除首尾空格后至少 32 字节。空值、短值、旧开发默认值会使 Worker 动态请求失败。先核对 Secret，再发版。更换密钥会使旧令牌失效。
- **启用 R2 时必须[核对并初始化存量](deployment.md#r2-budget)**。旧的 YYYY-MM:storage 只反映单月变化，无法安全推算存量。未初始化时预算内读取仍可用，写入和连通性测试返回 507。无需增加表，保留旧键供核查。
- 请重建前端和 Worker。验证构建输出放在临时目录，未覆盖现有 dist。未开启全静态模式，保留动态评论、快照同步和统计。
- 使用独立测试桶与 D1 验收。回滚时暂停写入，前后端一起回退，重新核对两套账本，旧版本不会识别新 storage 键。

## 改动位置与行为

| 文件及入口 | 修改及审核要点 |
| --- | --- |
| msxtworker/src/quota.rs、reserve.sql | 用单条条件 UPSERT 同时检查和预留本次请求涉及的存储和 A/B 次数。D1 读写错误、返回不完整或预算不足时停止对应操作。存储键固定为 storage，A/B 沿用 UTC 月键。阈值改成十进制 8/9 GB，A 类 80/90 万，B 类 800/900 万。超过上限返回 507。 |
| msxtworker/src/transfer.rs、release.sql | put_budgeted 统一写入预留。明确未写入退还字节，删除成功后用对象版本标记去重。已尝试操作次数不退。普通下载一次 B，有效 Range 两次 B，第二次在范围读取前预留。秒传查重、列举、删除前查大小、探针和合并读取都计入。 |
| transfer.rs 的 upload_complete、upload_abort | 临时分片按实际字节计入。全文件校验、写入和会话更新成功后才清理分片。取消上传按实际删除的对象释放。合并时需容纳临时分片和成品两份数据。 |
| msxtworker/scripts/quota_audit.py、msxtfronted/src/views/admin/DashboardView.vue、msxtfronted/src/api/index.ts | 离线生成查询或更新 SQL，后台显示未初始化及当月待核对提醒，删除零扣费承诺。工具依赖人工输入核实值，不自动读取账单。 |
| msxtworker/src/security.rs、lib.rs、scripts/deploy.mjs | 部署与运行时校验 JWT 配置。说明 Worker 内拦截仍有请求成本。后台路径只作为辅助措施。 |
| msxtworker/src/lock_failure.sql、security.rs、admin.rs | 单条语句独立累加登录来源和账号失败次数，绑定账号的邮箱验证码错误也计入。第 5、6 次临时锁 5 小时，第 7 次硬锁。临时锁期间被拒的请求不继续计数。 |
| msxtfronted/src/views/blog/BlogPostView.vue | 保留首次评论加载。评论区进入视口且标签页可见时才轮询，普通 20 秒，写作 8 秒。隐藏时停止，返回前台且评论区可见时刷新。切换文章或卸载时断开观察，忽略过期评论响应。无 IntersectionObserver 时仅按标签页可见性控制。 |
| msxtworker/src/d1.rs、README.md、docs/architecture.md、docs/security.md、docs/deployment.md | 去除未使用的数字默认值转换，修订请求估算、成本边界与迁移步骤。 |

## 本地验证

从项目根目录执行。SQL 测试使用临时 SQLite 和实际源码 SQL，不连接生产服务。

```powershell
python -B msxtworker/scripts/test_budget.py -v
node --check scripts/deploy.mjs
cargo test --offline --manifest-path msxtworker/Cargo.toml
cargo check --offline --release --target wasm32-unknown-unknown --manifest-path msxtworker/Cargo.toml
npm.cmd --prefix msxtfronted run build -- --outDir "$env:TEMP/msxt-review-$PID"
```

- Python 6 项通过。覆盖缺失存量与数据库异常、跨月和联合限额、两次读取预留及重复释放、16 个并发写入竞争最后 1 字节、独立账号计数、核对工具只读与更新行为。
- Rust 6 项通过，WASM release 检查和部署脚本语法检查通过。
- vue-tsc 与 Vite 生产构建通过。部分分包超过 500 kB，未改拆包策略。当前 Rust 工具链缺少 rustfmt，未执行自动格式化。

## 请 WorkBuddy 重点复核

- [ ] 在隔离 D1 中验证 WITH、MATERIALIZED、UPSERT RETURNING 和 Worker SDK 返回类型。确认 9,000,000,000 字节不截断，临界值恰好允许，超出 1 字节时 A 和存储均不变。模拟 D1 失败并确认未继续访问 R2。
- [ ] 使用测试桶核对普通下载、Range、秒传、列表、删除和探针的实际调用与预留差额。SQLite 测试覆盖 SQL，未执行线上 R2 请求。批量合并提前预留全部读取，中途失败可能高估。
- [ ] 核对重复上传分片、超时、删除失败、合并后清理失败。重复覆盖和不确定写入会保守高估，残留对象要先核实再清理。版本去重标记会占用 D1 空间。每次预留都会写 D1，需结合真实流量核算。
- [ ] 在测试环境验证 JWT 配置错误、正常登录、不同来源累计、邮箱与密码共享账号锁、临时锁到期和带外解锁。核对线上 Turnstile、平台 WAF 和通知配置。没有修改平台规则。
- [ ] 浏览器检查匿名首次首页通常有 snapshot-live 和 track 两次动态请求。文章另取评论。离开评论区、切后台、切换文章、卸载后观察网络面板，确认没有持续轮询或旧文章评论串入。
- [ ] 对照 Cloudflare 控制台检查账期、Standard 存储类型、其他桶和外部操作。应用计数不覆盖所有账单来源，不能承诺绝对零费用。参考 [R2 计费说明](https://developers.cloudflare.com/r2/pricing/) 和 [Static Assets 计费说明](https://developers.cloudflare.com/workers/static-assets/billing-and-limitations/)。
