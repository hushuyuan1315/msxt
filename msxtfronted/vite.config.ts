import { defineConfig, loadEnv } from 'vite'
import vue from '@vitejs/plugin-vue'
import { fileURLToPath, URL } from 'node:url'

export default defineConfig(({ mode }) => {
  const env = loadEnv(mode, process.cwd(), 'VITE_')
  const ADMIN_ENTRY = (env.VITE_ADMIN_ENTRY || '/change-me-admin-entry').replace(/\/+$/, '')
  return {
    plugins: [
      vue({
        features: {
          vapor: true,
        },
      }),
    ],
    resolve: {
      alias: {
        '@': fileURLToPath(new URL('./src', import.meta.url)),
      },
    },
    server: {
      port: 5173,
      proxy: {
        // 高熵管理入口转发到本地 Axum 的 /api（仅本地开发用，线上由 Worker 直接服务）
        [ADMIN_ENTRY + '/api']: {
          target: 'http://127.0.0.1:3001',
          rewrite: (p) => p.replace(ADMIN_ENTRY + '/api', '/api'),
        },
        '/api': 'http://127.0.0.1:3001',
        '/uploads': 'http://127.0.0.1:3001',
      },
    },
  }
})
