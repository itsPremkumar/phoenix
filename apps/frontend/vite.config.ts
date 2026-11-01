import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";
import path from "node:path";

export default defineConfig({
  plugins: [react()],
  define: {
    __PHOENIX_API_URL__: JSON.stringify(process.env.VITE_PHOENIX_API_URL || ""),
    __PHOENIX_API_TOKEN__: JSON.stringify(process.env.VITE_PHOENIX_API_TOKEN || ""),
  },
  resolve: {
    alias: { "@": path.resolve(__dirname, "src") },
  },
  server: {
    host: "127.0.0.1",
    port: 3000,
    strictPort: false,
    proxy: {
      "/api": {
        target: "http://127.0.0.1:8181",
        changeOrigin: true,
      },
    },
  },
  build: {
    outDir: "dist",
    sourcemap: true,
    target: "es2022",
  },
  // Tailwind v3 is wired through postcss.config.cjs, which Vite picks up
  // automatically. No extra css config is needed here.
});