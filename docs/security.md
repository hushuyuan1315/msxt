# 省请求核算与私有配置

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

## 本地私有配置

初始化脚本生成的密钥与真实资源 ID 只保存在本机，不随仓库分发。根 `.gitignore` 排除以下路径：

```
.workbuddy/
.env / .env.local / .env.deploy
msxtworker/wrangler.toml
msxtworker/scripts/allowlist.txt
msxtbackend/data/  msxtbackend/uploads/
msxtfronted/dist/  node_modules/
**/target/  **/.wrangler/  __pycache__/
```

仓库内的 `ADMIN_ENTRY`、`TURNSTILE_SITE_KEY` 等均以环境变量或占位值提供；`msxtfronted/public/data/bootstrap.json` 为不含真实文章的示例基线。推送前可执行 `node scripts/deploy.mjs check` 扫描拟入库文件中的敏感信息。
