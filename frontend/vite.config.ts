import { readFileSync } from "node:fs";
import type { IncomingMessage, ServerResponse } from "node:http";
import type { Socket } from "node:net";
import path from "node:path";
import { fileURLToPath } from "node:url";
import tailwindcss from "@tailwindcss/vite";
import react from "@vitejs/plugin-react";
import { visualizer } from "rollup-plugin-visualizer";
import { defineConfig, loadEnv, type PluginOption } from "vite";
import { VitePWA } from "vite-plugin-pwa";
import { inspectRepository } from "../scripts/inventory/production-inventory.mjs";
import {
  recordFrontendArtifact,
  requireFreshVerificationDirectory,
} from "../scripts/packaging/frontend-artifact.mjs";
import { documentBranding } from "./scripts/document-branding.mjs";
import { precompressDirectory } from "./scripts/precompress.mjs";
import { branding } from "./src/lib/branding";

export default defineConfig(({ command, mode }) => {
  const frontend = fileURLToPath(new URL(".", import.meta.url));
  const root = path.resolve(frontend, "..");
  const environment = loadEnv(mode, frontend, "");
  if (environment["VITE_PHOENIX_API_TOKEN"] || process.env["VITE_PHOENIX_API_TOKEN"]) {
    throw new Error(
      "Never put a machine API token in VITE_* configuration; browser authentication uses session cookies",
    );
  }
  const dist = process.env["PHOENIX_FRONTEND_VERIFY_DIST"];
  const outDir = dist ? requireFreshVerificationDirectory(root, dist) : "dist";
  const fingerprint =
    dist && command === "build" ? inspectRepository(root).verification_input_fingerprint : null;
  const endpoints = JSON.parse(
    readFileSync(path.resolve(root, "config/endpoints.json"), "utf8"),
  ) as { host: string; phoenix: number; dev_ui: number };
  const target = process.env["PHOENIX_API_URL"] || `http://${endpoints.host}:${endpoints.phoenix}`;
  const plugins: PluginOption[] = [
    tailwindcss(),
    react({
      // React Compiler through Oxc's Rust port (oxc-transform-react, an
      // optional peer pinned in package.json): the Babel preset route needs
      // @rolldown/plugin-babel and is far slower for the same transform.
      // logDiagnostics surfaces recoverable compiler diagnostics in the Vite
      // log; fatal ones always fail the build.
      compiler: { logDiagnostics: true },
    }),
    {
      name: "phoenix-document-branding",
      transformIndexHtml(html) {
        return documentBranding(html, branding);
      },
    },
    VitePWA({
      // A new service worker takes over immediately; stale precaches are purged
      // on activation, so an open tab is not stuck on old assets.
      registerType: "autoUpdate",
      // Registration is explicit in src/main.tsx, guarded so the Tauri desktop
      // webview never registers the worker; the plugin must not inject
      // registerSW.js into index.html.
      injectRegister: null,
      // Production-only worker: a dev-mode service worker caches the module
      // graph and masks live edits (and the explicit registration).
      devOptions: { enabled: false },
      // Mirrors public/manifest.webmanifest, the file the dev server serves.
      manifest: {
        name: "Phoenix",
        short_name: "Phoenix",
        start_url: "/",
        display: "standalone",
        background_color: "#09090b",
        theme_color: "#09090b",
        icons: [
          { src: "/icon-192.png", sizes: "192x192", type: "image/png" },
          { src: "/icon-512.png", sizes: "512x512", type: "image/png" },
        ],
      },
      workbox: {
        // Precache only the offline shell: the HTML entry, every stylesheet,
        // the entry/react/icons chunks, the manifest icons and the brand
        // images. The lazy section chunks, markdown, jsQR and the other
        // on-demand helpers are runtime-cached on first visit below, so the
        // first load does not download views the operator may never open.
        globPatterns: [
          "index.html",
          "assets/*.css",
          "assets/index-*.js",
          "assets/react-*.js",
          "assets/icons-*.js",
          "*.{ico,png,svg}",
          "assets/*.{avif,png}",
        ],
        // Same-origin scripts and styles that missed the precache are cached
        // when a view first loads them, so visited views keep working offline.
        // CacheFirst serves them from the cache afterwards; the expiration
        // bounds the cache so it cannot grow with every section ever opened.
        // /api responses never match: they are not script or style requests.
        runtimeCaching: [
          {
            urlPattern: ({ request, url }) =>
              url.origin === self.location.origin &&
              (request.destination === "script" || request.destination === "style"),
            handler: "CacheFirst",
            options: {
              cacheName: "phoenix-runtime-assets",
              expiration: { maxEntries: 120, maxAgeSeconds: 60 * 60 * 24 * 30 },
            },
          },
        ],
        // The generated navigation route serves the cached shell for deep
        // links; keep /api navigations on the network so the API contract is
        // never shadowed by index.html.
        navigateFallbackDenylist: [/^\/api\//],
      },
    }),
  ];
  // Vite already preloads the entry's static imports, which today includes
  // the react and icons vendor chunks. This plugin makes those two preloads an
  // invariant of the config instead of a side effect of the entry graph: if
  // the entry stops importing them eagerly, the browser still fetches them in
  // parallel with the entry instead of discovering them one waterfall hop
  // later. Links already present in the HTML are never duplicated.
  let base = "/";
  plugins.push({
    name: "phoenix-vendor-preloads",
    apply: "build",
    configResolved(config) {
      base = config.base;
    },
    transformIndexHtml: {
      order: "post",
      handler(html, ctx) {
        if (!ctx.bundle) return html;
        const links: string[] = [];
        for (const output of Object.values(ctx.bundle)) {
          if (output.type !== "chunk") continue;
          if (output.name !== "react" && output.name !== "icons") continue;
          const href = `${base}${output.fileName}`;
          if (html.includes(href)) continue;
          links.push(`    <link rel="modulepreload" crossorigin href="${href}">`);
        }
        return links.length === 0
          ? html
          : html.replace("</head>", `${links.join("\n")}\n  </head>`);
      },
    },
  });
  if (dist && fingerprint)
    plugins.push({
      name: "phoenix-verification-receipt",
      closeBundle() {
        if (inspectRepository(root).verification_input_fingerprint !== fingerprint) {
          throw new Error(
            "Verification inputs changed during the frontend build; choose a fresh artifact id and rebuild",
          );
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
  // Bundle analysis is opt-in: set ANALYZE before building, e.g.
  // `$env:ANALYZE='1'` (PowerShell) or `set ANALYZE=1` (cmd), then run
  // `bun run analyze`. The script itself is a plain `vite build` because
  // npm scripts cannot set an environment variable portably on Windows.
  // The report lands beside the build output: dist/stats.html by default.
  if (process.env["ANALYZE"])
    plugins.push(
      visualizer({
        filename: path.resolve(frontend, outDir, "stats.html"),
        gzipSize: true,
        brotliSize: true,
        template: "treemap",
      }),
    );
  return {
    plugins,
    define: {
      __PHOENIX_ENDPOINTS__: JSON.stringify(endpoints),
    },
    resolve: {
      alias: { "@": path.resolve(frontend, "src") },
    },
    optimizeDeps: {
      // Pre-bundle the runtime dependencies the app imports on first paint.
      // Lazy-only modules (react-markdown/remark-gfm are behind
      // components/agent-ui/LazyMarkdownMessage; qrcode/jsqr are QR-only paths)
      // are intentionally omitted so dev cold start does not prebundle them.
      include: [
        "react",
        "react-dom",
        "react-dom/client",
        "react-router-dom",
        "lucide-react",
        "class-variance-authority",
        "clsx",
        "tailwind-merge",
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
            proxy.on(
              "error",
              (error: Error, _request: IncomingMessage, response: ServerResponse | Socket) => {
                if ("writeHead" in response && !response.headersSent) {
                  response.writeHead(503, { "Content-Type": "application/json" });
                  response.end(
                    JSON.stringify({ error: "phoenix_api_unavailable", detail: error.message }),
                  );
                }
              },
            );
          },
        },
      },
    },
    build: {
      outDir,
      emptyOutDir: !dist,
      sourcemap: false,
      target: "es2022",
      // Compressed-size reporting gzip/brotli walks every chunk on every build;
      // bundle size is enforced by `check:bundle` instead.
      reportCompressedSize: false,
      // The polyfill module exists for browsers without native modulepreload
      // support; this app only ever runs in Tauri's WebView2/WebKit or a current
      // desktop browser, so the extra module and its runtime are pure startup
      // cost.
      modulePreload: { polyfill: false },
      // Name the CSS optimizer explicitly: Tailwind v4 already emits through
      // Lightning CSS, so letting Vite minify CSS with anything else means two
      // different optimizers on the same stylesheet. lightningcss is declared in
      // package.json for exactly this.
      cssMinify: "lightningcss",
      rollupOptions: {
        output: {
          // Rolldown's Oxc minifier strips console.* calls and debugger
          // statements from the production bundle. Vite passes `minify: true`
          // for the client build, and a MinifyOptions object replaces it; the
          // compress object keeps Oxc's default compression passes and only
          // overrides these two drops.
          minify: {
            compress: { dropConsole: true, dropDebugger: true },
          },
          // Rolldown (Vite 8) replaced Rollup's `manualChunks` with
          // `codeSplitting` groups; a `manualChunks` object is silently broken
          // here and would merge these vendors back into the entry chunk.
          // `advancedChunks` was the earlier spelling of this option and is
          // deprecated, so it must not come back.
          codeSplitting: {
            groups: [
              {
                // `react-dom` alone only matches the legacy entry; the client
                // renderer lives behind `react-dom/client` and would otherwise
                // stay in the app chunk, invalidating the vendor cache on every
                // app change. The react group outranks icons so a module that
                // matches both (none today) lands in the framework chunk.
                name: "react",
                test: /node_modules[\\/](?:react|react-dom|react-router|react-router-dom|scheduler)[\\/]/,
                priority: 20,
              },
              // No manual `markdown` chunk: react-markdown + remark-gfm are only
              // reached through the lazy boundary in
              // `components/agent-ui/LazyMarkdownMessage`, so the bundler splits
              // them into their own on-demand chunk. Naming them as a manual
              // chunk made every JSX-rendering chunk statically import it (the
              // JSX runtime was bundled there), which put markdown back in the
              // boot preload list.
              { name: "icons", test: /node_modules[\\/]lucide-react[\\/]/, priority: 10 },
            ],
          },
        },
      },
    },
    // Tailwind v4 is compiled by the @tailwindcss/vite plugin above; there is
    // deliberately no postcss.config.cjs, or Vite would run Tailwind twice.
  };
});
