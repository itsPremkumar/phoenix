import path from "node:path";
import { fileURLToPath } from "node:url";
import { PHASE_DEVELOPMENT_SERVER } from "next/constants.js";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const WINDOWS_VOLUME_ROOT_NOISE = /^[A-Z]:[\\/](?:DumpStack(?:\.log)?(?:\.tmp)?|pagefile\.sys|hiberfil\.sys|swapfile\.sys|System Volume Information(?:[\\/].*)?|\$RECYCLE\.BIN(?:[\\/].*)?)$/i;

function ignoreGlobPattern(pattern) {
  let source = "^";
  for (let index = 0; index < pattern.length; index += 1) {
    const character = pattern[index];
    if (character === "*" && pattern[index + 1] === "*") {
      index += 1;
      if (pattern[index + 1] === "/" || pattern[index + 1] === "\\\\") {
        index += 1;
        source += "(?:.*[\\\\/])?";
      } else {
        source += ".*";
      }
    } else if (character === "*") {
      source += "[^\\\\/]*";
    } else if (character === "/" || character === "\\\\") {
      source += "[\\\\/]";
    } else {
      source += character.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
    }
  }
  return new RegExp(`${source}$`, "i");
}

// The Phoenix runtime this UI talks to.
//
// The browser never addresses the runtime directly: every `/api/*` request
// is answered by the route handler in `src/app/api/[...path]/route.ts`,
// which relays it to the runtime and translates the few contracts that
// differ. That handler is the only path from the browser to the runtime.
//
// The runtime's address is read by the relay from PHOENIX_API_URL, so it is
// a server-side variable and never reaches the client bundle. It is named
// here only so the build fails loudly if the variable is misspelled.
const gatewayBase = (process.env.PHOENIX_API_URL || "http://127.0.0.1:8181").replace(/\/+$/, "");
if (!/^https?:\/\//.test(gatewayBase)) {
  throw new Error(`PHOENIX_API_URL must be an absolute http(s) URL; got "${gatewayBase}".`);
}

/**
 * The dev server and the production build get SEPARATE output directories.
 *
 * `next dev` deletes everything under its `distDir` (except `cache/`) when it
 * starts - measured in this Next build at
 * `dist/esm/server/dev/hot-reloader-webpack.js:581` calling `clean()`, which is
 * `recursiveDelete(join(dir, distDir), /^cache/)`. Sharing one directory
 * therefore means starting the dev server DESTROYS the production build, and
 * then two things go wrong with nothing to indicate why:
 *
 *   - `start.ps1:629` and `recovery/watchdog.ps1:436` both gate the production
 *     path on `Test-Path frontend\.next\BUILD_ID`. Once a dev run has deleted
 *     it, every boot silently falls back to `next dev` and its cold compile.
 *   - The next `next build` then consumes dev-written Pages Router bookkeeping
 *     and dies in "Collecting page data" with
 *     `PageNotFoundError: Cannot find module for page: /_document`.
 *
 * `.next/dev` rather than a sibling like `.next-dev` on purpose: the shipped
 * `frontend/.gitignore` already ignores `.next/` at any depth, so the split
 * cannot leave an untracked build tree behind, and `tsconfig.json`'s existing
 * `.next/types` include still covers the dev server's generated types.
 *
 * The production path deliberately stays exactly `.next` - that path is the
 * contract `start.ps1` and `recovery/watchdog.ps1` read.
 */
const DEV_DIST_DIR = ".next/dev";
const PROD_DIST_DIR = ".next";

/** @type {(phase: string) => import('next').NextConfig} */
export default function nextConfig(phase) {
  const lowMemoryBuild = process.env.PHOENIX_LOW_MEMORY === "1";
  const verificationDir = process.env.PHOENIX_FRONTEND_VERIFY_DIST;
  if (verificationDir && !/^\.next\/verify-[a-z0-9-]{1,80}$/.test(verificationDir)) {
    throw new Error("PHOENIX_FRONTEND_VERIFY_DIST must be a dedicated .next/verify-<id> directory");
  }
  return {
    reactStrictMode: true,
    devIndicators: false,
    // The dev server owns its own directory; every other phase (production
    // build, production server, export, typegen) shares the build directory.
    distDir: phase === PHASE_DEVELOPMENT_SERVER ? DEV_DIST_DIR : (verificationDir || PROD_DIST_DIR),
    ...(verificationDir && phase !== PHASE_DEVELOPMENT_SERVER ? {
      typescript: { tsconfigPath: `.next/verification-config/${verificationDir.slice(".next/".length)}.json` },
    } : {}),
    output: process.env.NEXT_CONFIG_BUILD_OUTPUT === "standalone" ? "standalone" : undefined,
    // Pin the tracing root to this app: a stray package-lock.json in an ancestor
    // folder (e.g. the Windows home dir) otherwise hijacks workspace inference.
    outputFileTracingRoot: __dirname,
    experimental: {
      webpackMemoryOptimizations: true,
      ...(lowMemoryBuild ? {
        cpus: 1,
        webpackBuildWorker: true,
        parallelServerCompiles: false,
        parallelServerBuildTraces: false,
      } : {}),
    },
    async headers() {
      return [
        {
          source: "/(.*)",
          headers: [
            {
              key: "Permissions-Policy",
              value: "microphone=(self), camera=(self), geolocation=()",
            },
          ],
        },
      ];
    },
    // There are no `rewrites()` on purpose.
    //
    // A rewrite declared here is an *afterFiles* rewrite, and Next.js
    // resolves afterFiles rewrites BEFORE it resolves dynamic routes. The
    // relay is a dynamic route (`app/api/[...path]/route.ts`), so an
    // afterFiles rewrite of `/api/*` would shadow it: the request would be
    // proxied straight to the runtime and would never be translated. That
    // is exactly the failure this comment exists to prevent — the app would
    // look like it works, and every contract difference would come back
    // unbridged.
    //
    // The relay is the only path from the browser to the runtime.
    webpack: (config) => {
      // Watchpack's glob ignores still stat Windows volume-root files during
      // the initial scan (for example C:\pagefile.sys and
      // C:\System Volume Information). Match those absolute paths before the
      // watcher touches them, while retaining any ignores supplied by Next.
      const existingIgnored = config.watchOptions?.ignored;
      const ignored = Array.isArray(existingIgnored)
        ? existingIgnored
        : existingIgnored
          ? [existingIgnored]
          : [];
      const ignorePatterns = ignored.map((pattern) =>
        pattern instanceof RegExp ? pattern : ignoreGlobPattern(pattern),
      );
      ignorePatterns.push(WINDOWS_VOLUME_ROOT_NOISE);
      config.watchOptions = {
        ...config.watchOptions,
        // Webpack accepts one RegExp, or an array of strings, but not a mixed
        // array. Combine the upstream globs into a single matcher to preserve
        // Next's ignores and handle the drive-root EINVAL paths.
        ignored: new RegExp(`(?:${ignorePatterns.map((pattern) => pattern.source).join("|")})`, "i"),
      };
      return config;
    },
  };
}
