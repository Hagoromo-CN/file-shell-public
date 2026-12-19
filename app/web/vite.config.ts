import { defineConfig } from 'vite'
import react from '@vitejs/plugin-react'

// 构建输出到 server/static —— Rust 端 include_dir!("static") 直接吃构建产物
// Tauri CLI 构建 APK 时自动先跑 vite build
export default defineConfig({
  plugins: [react()],
  base: '/static/',
  build: {
    outDir: '../../server/static',
    emptyOutDir: true,
    assetsDir: '.',
    rollupOptions: {
      output: {
        entryFileNames: 'app-[hash].js',
        chunkFileNames: 'app-[hash].js',
        assetFileNames: 'app-[hash].[ext]',
      },
    },
  },
})
