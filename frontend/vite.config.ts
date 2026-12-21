import { defineConfig } from 'vite';
export default defineConfig({
  clearScreen: false,
  esbuild: { jsx: 'automatic' },
  server: { port: 1420, host: '127.0.0.1', strictPort: true },
  build: {
    target: 'es2022',
    rollupOptions: {
      output: {
        manualChunks(id) {
          if (/node_modules\/(react|react-dom|scheduler)\//.test(id)) return 'react';
        },
      },
    },
  },
});
