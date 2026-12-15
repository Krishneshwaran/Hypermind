import path from 'node:path'
import tailwindcss from '@tailwindcss/vite'
import react from '@vitejs/plugin-react'
import { defineConfig, loadEnv } from 'vite'

// The API address comes from the repo-root .env (HYPERMIND_API_ADDR), so the dev proxy follows it.
export default defineConfig(({ mode }) => {
  const root = import.meta.dirname
  const env = loadEnv(mode, path.resolve(root, '../..'), '')
  const api = `http://${process.env.HYPERMIND_API_ADDR ?? env.HYPERMIND_API_ADDR ?? '127.0.0.1:8080'}`
  return {
    plugins: [react(), tailwindcss()],
    // Shown on the MCP tokens page; the MCP endpoint is served by the API, not by Vite.
    define: { 'import.meta.env.VITE_MCP_URL': JSON.stringify(process.env.HYPERMIND_MCP_URL ?? env.HYPERMIND_MCP_URL ?? `${api}/mcp`) },
    resolve: { alias: { '@': path.resolve(root, 'src') } },
    server: {
      host: '127.0.0.1',
      port: 3000,
      strictPort: true,
      fs: { allow: ['../..'] }, // the legal pages import Markdown from docs/legal
      proxy: { '/v1': api, '/healthz': api, '/readyz': api },
    },
  }
})