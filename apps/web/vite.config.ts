import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

// The build lands in `dist`, which the Rust server serves as static files. The dev server
// proxies the API to the local Phoenix instance so the app can be developed against a
// running backend.
export default defineConfig({
  plugins: [react()],
  build: {
    outDir: "dist",
    emptyOutDir: true,
    sourcemap: true,
  },
  server: {
    port: 5173,
    proxy: {
      "/api": {
        target: "http://127.0.0.1:8181",
        changeOrigin: true,
      },
    },
  },
});
