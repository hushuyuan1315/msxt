# 省请求核算与开源脱敏

## 省请求核算（Workers Free 100,000 次/天）

| 请求来源 | 次数 |
| --- | --- |
| 首页 / 列表 / 文章正文 / 分类 / 标签 / 设置 / 联系方式 / `bootstrap.json` | **0**（Static Assets + 内存快照） |
| `/api/snapshot-live`（只读 KV，60 秒浏览器缓存） | 冷启动通常 1 次，200 响应可缓存 60 秒 |
| `/api/track` | 每浏览器每天 1 次 |
| 评论列表与轮询 | 打开文章 1 次；评论区可见时 8s（写评论）/ 20s（常规），后台暂停 |
| 发评论、评论点赞 | 点一次 1 次，写 D1 |
| 后台操作 | 按实际请求计，Worker 内拒绝也算调用 |

假设 100 人各冷启动一次并停留在可见评论区 3 分钟，按常规轮询估算约 **1,200 次/天（约额度的 1.2%）**。评论写 D1，**完全不占 KV 的 1,000 次写/天**；发布快照、邮件验证码等功能会使用 KV。参考额度：Workers 10 万请求/天、KV 1,000 写/天 + 10 万读/天、D1 500 万行读/天 + 10 万行写/天。

## 开源脱敏清单（已处理）

本仓库**不含作者任何真实数据**。仓库已配置根 `.gitignore`，以下文件只存在于本机、绝不入库：

```
.workbuddy/                 # 记忆与本机备份
.env / .env.local / .env.deploy
msxtworker/wrangler.toml    # 真实 D1/KV ID、域名、高熵入口、Turnstile Site Key
msxtworker/scripts/allowlist.txt  # 本机 IP 白名单
msxtbackend/data/  uploads/ .verify*
msxtfronted/dist/  node_modules/
**/target/  **/.wrangler/  __pycache__/
```

已做的代码级脱敏：

- `ADMIN_ENTRY` 由环境变量注入（`VITE_ADMIN_ENTRY` / wrangler `[vars]`），源码默认值仅为占位；
- `wrangler.toml.example`、`.env.example`、所有 `scripts/*.py` 与 `refresh-snapshot.mjs` 中的域名、邮箱、入口均为占位或环境变量；
- `msxtfronted/public/data/bootstrap.json` 已替换为 0 文章的干净示例数据；
- 推送前执行 `node scripts/deploy.mjs check` 可自动扫描拟入库文件中是否残留真实域名、邮箱、高熵入口、Site Key、KV ID、Resend Key 或真实姓名。

> 另请确认 Git 历史中没有旧密钥（特别是曾经明文出现过的 Resend Key，应在 Resend 控制台先 Revoke 再换新的）。
