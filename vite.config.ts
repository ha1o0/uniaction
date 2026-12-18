import { defineConfig } from 'vite';
import react from '@vitejs/plugin-react';
import tailwindcss from '@tailwindcss/vite';
export default defineConfig({
  plugins: [react(), tailwindcss()],
  server: { host: '127.0.0.1', port: 1420, strictPort: true,
    watch: { ignored: ['**/src-tauri/**', '**/.runtime/**', '**/test-results/**'] },
    proxy: { '/api': { target: 'http://127.0.0.1:' + (process.env.UNIACTION_PORT ?? '19421'), changeOrigin: true, headers: process.env.UNIACTION_DEV_TOKEN ? { Authorization: 'Bearer ' + process.env.UNIACTION_DEV_TOKEN } : {} } },
  },
  clearScreen: false, envPrefix: ['VITE_', 'TAURI_ENV_*'],
  build: { target: 'es2022' },
});
