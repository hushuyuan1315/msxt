/**
 * 高熵管理入口：与 msxtworker/wrangler.toml 的 ADMIN_ENTRY 保持一致。
 * 后台页面与所有认证/管理 API 只挂载在此前缀下，公开域名不留 /admin、/login 等可猜路径。
 * 轮换入口时请同时更新 wrangler.toml、本文件与 scripts/apply_waf.py，然后重新构建部署。
 */
// 由部署环境变量 VITE_ADMIN_ENTRY 注入；仓库中绝不写死真实高熵入口
const envEntry = import.meta.env.VITE_ADMIN_ENTRY as string | undefined
export const ADMIN_ENTRY = (envEntry || '/change-me-admin-entry').replace(/\/+$/, '')

export const isAdminPath = (path: string): boolean => path.startsWith(ADMIN_ENTRY)
