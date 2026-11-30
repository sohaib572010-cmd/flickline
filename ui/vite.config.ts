import { defineConfig } from 'vite';
import solid from 'vite-plugin-solid';

// `--mode mock` runs the UI in a plain browser against the WASM model
// (cl-wasm) instead of the Tauri backend (PLAN §15, ADR-0005).
export default defineConfig(({ mode }) => ({
  plugins: [solid()],
  clearScreen: false,
  define: {
    __FLICKLINE_MOCK__: JSON.stringify(mode === 'mock'),
  },
  server: { port: 1420, strictPort: true },
  build: { target: 'es2022', sourcemap: true, chunkSizeWarningLimit: 4000 },
  test: {
    environment: 'jsdom',
    globals: true,
    include: ['tests/**/*.test.{ts,tsx}'],
  },
}));
