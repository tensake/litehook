import { defineConfig } from 'vite';
import solidPlugin from '@solidjs/vite-plugin';

export default defineConfig({
  plugins: [solidPlugin()],
  build: {
    target: 'esnext',
    outDir: 'dist',
    emptyOutDir: true,
  },
  server: {
    port: 5173,
    proxy: {
      '/sources': 'http://localhost:4101',
      '/accounts': 'http://localhost:4101',
      '/history': 'http://localhost:4101',
      '/health': 'http://localhost:4101',
    },
  },
});
