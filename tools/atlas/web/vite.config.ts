import tailwindcss from '@tailwindcss/vite'
import react from '@vitejs/plugin-react'
import { fileURLToPath } from 'node:url'
import { defineConfig } from 'vite'

// The local checkout the inspector's vscode:// links open: this file sits at <repo>/tools/atlas/web.
const repoDir = fileURLToPath(new URL('../../..', import.meta.url)).replace(/\/$/, '')

// base './': dist/ is served as plain files by `atlas.py serve` (http.server), so every URL stays relative.
export default defineConfig({
  base: './',
  define: { __REPO_DIR__: JSON.stringify(repoDir) },
  plugins: [react(), tailwindcss()],
  server: { host: '127.0.0.1' },
  preview: { host: '127.0.0.1' },
})
