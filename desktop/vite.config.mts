import react from '@vitejs/plugin-react'
import { defineConfig } from 'vite'

// WebKit (WebKitGTK on Linux, WKWebView on macOS) still needs prefixes such as -webkit-user-select, which the
// minifier drops for a Chromium-only target; WebView2 (Windows) is Chromium.
const targets = ['chrome105', 'safari15']

export default defineConfig({
  base: './',
  plugins: [react()],
  clearScreen: false,
  server: { port: 1420, strictPort: true },
  build: {
    outDir: 'dist',
    emptyOutDir: true,
    target: targets,
    cssTarget: targets,
    // The content security policy allows images from the app itself only, so none may become a data: URL.
    assetsInlineLimit: 0,
  },
})
