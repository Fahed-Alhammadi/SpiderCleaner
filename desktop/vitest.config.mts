import react from '@vitejs/plugin-react'
import { defineConfig } from 'vitest/config'

export default defineConfig({
  plugins: [react()],
  test: {
    environment: 'jsdom',
    include: ['tests/**/*.test.{ts,tsx}'],
    // Every wait of a test starts from a settled window (see the file). Loaded for every test file, so a
    // new one cannot forget it.
    setupFiles: ['tests/settle.ts'],
    restoreMocks: true,
  },
})
