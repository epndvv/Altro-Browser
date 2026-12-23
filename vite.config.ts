import { defineConfig } from "vite";
import preact from "@preact/preset-vite";

export default defineConfig({
  plugins: [preact()],
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
    watch: { ignored: ["**/src-tauri/**"] },
  },
  build: {
    target: "es2022",
    cssMinify: true,
    // Keep the static shell in one request. Only tools and internal pages
    // requested via import() should pay for separate WebView2 asset loads.
    rollupOptions: {
      output: { manualChunks: { shell: ["./src/main.tsx"] } },
    },
    reportCompressedSize: true,
  },
});
