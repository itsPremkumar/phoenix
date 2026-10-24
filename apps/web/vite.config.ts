import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

// The build lands in `dist`, which the Rust server serves as static files. The dev server
// proxies the API to the local Phoenix instance so the app can be developed against a
// running backend.
//
// Two entries: `index.html` is the workspace UI (a static document whose assets come
// from `public/assets`), and `react.html` is the React application. The Rust server
// serves the workspace document at `/`; the React app is reachable at `/react.html`.
export default defineConfig({
  plugins: [react()],
  build: {
    outDir: "dist",
    emptyOutDir: true,
    sourcemap: true,
    rollupOptions: {
      input: {
        main: "index.html",
        react: "react.html",
      },
    },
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
