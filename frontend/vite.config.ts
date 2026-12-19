import { defineConfig, loadEnv, type PluginOption } from "vite";
import react from "@vitejs/plugin-react";
import tailwindcss from "@tailwindcss/vite";
import path from "node:path";
import { fileURLToPath } from "node:url";
import type { IncomingMessage, ServerResponse } from "node:http";
import type { Socket } from "node:net";
import { readFileSync } from "node:fs";
import { recordFrontendArtifact, requireFreshVerificationDirectory } from "../scripts/packaging/frontend-artifact.mjs";
import { inspectRepository } from "../scripts/inventory/production-inventory.mjs";
import { branding } from "./src/lib/branding";
import { documentBranding } from "./scripts/document-branding.mjs";
import { precompressDirectory } from "./scripts/precompress.mjs";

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
  const plugins: PluginOption[] = [tailwindcss(), react(), {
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
  plugins.push({
    // First-load transfer is ~3.4 MB of raw JS/CSS/HTML; gzip brings that to
    // ~1 MB and Brotli to ~0.7 MB. The gateway serves these siblings through
    // ServeDir::precompressed_br()/precompressed_gzip(), so they must be
    // regenerated on every build: `vite build --watch` would otherwise leave a
    // stale .br/.gz beside a fresh asset and the backend would serve stale
    // bytes. writeBundle runs before the verification receipt's closeBundle.
    name: "phoenix-precompress-assets",
    apply: "build",
    writeBundle(options) {
      precompressDirectory(options.dir ?? path.resolve(frontend, outDir));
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
  optimizeDeps: {
    // Pre-bundle the runtime dependencies the app imports on first paint (or
    // from lazy routes) so a dev-server start does not re-optimize and reload
    // the page when they are discovered late.
    include: [
      "react",
      "react-dom",
      "react-dom/client",
      "react-router-dom",
      "react-markdown",
      "remark-gfm",
      "lucide-react",
      "class-variance-authority",
      "clsx",
      "tailwind-merge",
      "qrcode",
      "jsqr",
    ],
  },
  server: {
    host: endpoints.host,
    port: endpoints.dev_ui,
    strictPort: true,
    warmup: {
      // Transform the entry graph before the first request arrives.
      clientFiles: ["./src/main.tsx", "./src/App.tsx"],
    },
    watch: {
      // Playwright writes browser profiles, screenshots and reports into the
      // frontend tree, and tooling drops typecheck logs there too. Watching a
      // locked generated file crashes Vite with EBUSY, so those are excluded.
      ignored: [
        "**/.pw-cache/**",
        "**/.pw-tmp/**",
        "**/.verification/**",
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
        configure: (proxy) => {
          // The dev backend restarts on every Rust rebuild. A request that
          // lands in that window is refused, and the default handler dumps an
          // unhandled proxy error; answer 503 instead so the UI can show an
          // unavailable state and retry on the next poll.
          proxy.on("error", (error: Error, _request: IncomingMessage, response: ServerResponse | Socket) => {
            if ("writeHead" in response && !response.headersSent) {
              response.writeHead(503, { "Content-Type": "application/json" });
              response.end(JSON.stringify({ error: "phoenix_api_unavailable", detail: error.message }));
            }
          });
        },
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
        // Rolldown (Vite 8) replaced Rollup's `manualChunks` with
        // `advancedChunks` groups; a `manualChunks` object is silently broken
        // here and would merge these vendors back into the entry chunk.
        advancedChunks: {
          groups: [
            {
              // `react-dom` alone only matches the legacy entry; the client
              // renderer lives behind `react-dom/client` and would otherwise
              // stay in the app chunk, invalidating the vendor cache on every
              // app change.
              name: "react",
              test: /node_modules[\\/](?:react|react-dom|react-router|react-router-dom|scheduler)[\\/]/,
            },
            // No manual `markdown` chunk: react-markdown + remark-gfm are only
            // reached through the lazy boundary in
            // `components/agent-ui/LazyMarkdownMessage`, so the bundler splits
            // them into their own on-demand chunk. Naming them as a manual
            // chunk made every JSX-rendering chunk statically import it (the
            // JSX runtime was bundled there), which put markdown back in the
            // boot preload list.
            { name: "icons", test: /node_modules[\\/]lucide-react[\\/]/ },
          ],
        },
      },
    },
  },
  // Tailwind v4 is compiled by the @tailwindcss/vite plugin above; there is
  // deliberately no postcss.config.cjs, or Vite would run Tailwind twice.
  };
});
