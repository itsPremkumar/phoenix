import { defineConfig, loadEnv, type PluginOption } from "vite";
import react from "@vitejs/plugin-react";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { readFileSync } from "node:fs";
import { recordFrontendArtifact, requireFreshVerificationDirectory } from "../scripts/packaging/frontend-artifact.mjs";
import { inspectRepository } from "../scripts/inventory/production-inventory.mjs";
import { branding } from "./src/lib/branding";
import { documentBranding } from "./scripts/document-branding.mjs";

export default defineConfig(({ command, mode }) => {
  const frontend = fileURLToPath(new URL(".", import.meta.url));
  const root = path.resolve(frontend, "..");
  const environment = loadEnv(mode, frontend, "");
  if (environment.VITE_PHOENIX_API_TOKEN || process.env.VITE_PHOENIX_API_TOKEN) {
    throw new Error("Never put a machine API token in VITE_* configuration; browser authentication uses session cookies");
  }
  const dist = process.env.PHOENIX_FRONTEND_VERIFY_DIST;
  const outDir = dist ? requireFreshVerificationDirectory(root, dist) : "dist";
  const fingerprint = dist && command === "build" ? inspectRepository(root).verification_input_fingerprint : null;
  const endpoints = JSON.parse(
    readFileSync(path.resolve(root, "config/endpoints.json"), "utf8"),
  ) as { host: string; phoenix: number; dev_ui: number };
  const target = process.env.PHOENIX_API_URL || `http://${endpoints.host}:${endpoints.phoenix}`;
  const plugins: PluginOption[] = [react(), {
    name: "phoenix-document-branding",
    transformIndexHtml(html) { return documentBranding(html, branding); },
  }];
  if (dist && fingerprint) plugins.push({
    name: "phoenix-verification-receipt",
    closeBundle() {
      if (inspectRepository(root).verification_input_fingerprint !== fingerprint) {
        throw new Error("Verification inputs changed during the frontend build; choose a fresh artifact id and rebuild");
      }
      recordFrontendArtifact(root, dist, fingerprint);
    },
  });
  return {
  plugins,
  define: {
    __PHOENIX_ENDPOINTS__: JSON.stringify(endpoints),
  },
  resolve: {
    alias: { "@": path.resolve(frontend, "src") },
  },
  server: {
    host: endpoints.host,
    port: endpoints.dev_ui,
    strictPort: false,
    watch: {
      // Playwright writes browser profiles, screenshots and reports into the
      // frontend tree, and tooling drops typecheck logs there too. Watching a
      // locked generated file crashes Vite with EBUSY, so those are excluded.
      ignored: [
        "**/.pw-tmp/**",
        "**/test-results/**",
        "**/playwright-report/**",
        "**/*.log",
        // Tooling redirects typecheck/test output into .txt captures in this
        // directory; watching one while it is locked crashes Vite.
        "**/*.txt",
      ],
    },
    proxy: {
      "/api": {
        target,
        changeOrigin: true,
        ws: true,
      },
    },
  },
  build: {
    outDir,
    emptyOutDir: !dist,
    sourcemap: false,
    target: "es2022",
    rollupOptions: {
      output: {
        manualChunks: {
          // `react-dom` alone only matches the legacy entry; the client
          // renderer lives behind `react-dom/client` and would otherwise stay
          // in the app chunk, invalidating the vendor cache on every app change.
          react: ["react", "react-dom", "react-dom/client", "react-router-dom"],
          markdown: ["react-markdown", "remark-gfm"],
          icons: ["lucide-react"],
        },
      },
    },
  },
  // Tailwind v3 is wired through postcss.config.cjs, which Vite picks up
  // automatically. No extra css config is needed here.
  };
});
