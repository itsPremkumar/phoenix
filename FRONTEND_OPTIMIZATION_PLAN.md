# Phoenix Frontend Optimization Plan

**Current State Analysis:**
- React 19 + Vite 6 + TypeScript + Tailwind CSS v3.4 + Bun
- Total JS bundle: ~3.5 MB (raw), ~1.1 MB gzipped
- Total CSS bundle: ~101 KB (raw), ~17 KB gzipped
- 75+ chunks with manual chunking for vendors
- Already using `React.lazy` for route-level code splitting
- Using `lucide-react` extensively (563 icons imported via barrel imports in 50+ files)

---

## Phase 1: Quick Wins (1-2 days, ~30-40% bundle reduction)

### 1.1 Fix lucide-react Barrel Imports (HIGHEST IMPACT)
**Current Problem:** 50+ files import from `lucide-react` using named imports from barrel, defeating tree-shaking.

**Solution:** Create a local icon registry that re-exports only used icons.

```typescript
// src/lib/icons.ts - Single source of truth
export { Activity } from "lucide-react";
export { AlertCircle } from "lucide-react";
export { AlertTriangle } from "lucide-react";
export { ArrowDown } from "lucide-react";
export { ArrowRight } from "lucide-react";
export { ArrowUp } from "lucide-react";
export { ArrowUpCircle } from "lucide-react";
export { AudioLines } from "lucide-react";
export { Ban } from "lucide-react";
export { BookOpen } from "lucide-react";
export { Bot } from "lucide-react";
export { Brain } from "lucide-react";
export { Building2 } from "lucide-react";
export { CalendarClock } from "lucide-react";
export { Check } from "lucide-react";
export { CheckCircle2 } from "lucide-react";
export { ChevronDown } from "lucide-react";
export { ChevronRight } from "lucide-react";
export { ChevronUp } from "lucide-react";
export { CircleDashed } from "lucide-react";
export { CircleSlash } from "lucide-react";
export { Clock } from "lucide-react";
export { Clock3 } from "lucide-react";
export { Code2 } from "lucide-react";
export { Compass } from "lucide-react";
export { Copy } from "lucide-react";
export { Cpu } from "lucide-react";
export { Download } from "lucide-react";
export { Edit3 } from "lucide-react";
export { Eye } from "lucide-react";
export { ExternalLink } from "lucide-react";
export { FileDown } from "lucide-react";
export { FileText } from "lucide-react";
export { Files } from "lucide-react";
export { FolderOpen } from "lucide-react";
export { FolderPlus } from "lucide-react";
export { Gauge } from "lucide-react";
export { Globe } from "lucide-react";
export { Hand } from "lucide-react";
export { Info } from "lucide-react";
export { KeyRound } from "lucide-react";
export { Layers } from "lucide-react";
export { Layers3 } from "lucide-react";
export { LifeBuoy } from "lucide-react";
export { ListChecks } from "lucide-react";
export { Loader2 } from "lucide-react";
export { Lock } from "lucide-react";
export { MessageSquare } from "lucide-react";
export { Mic } from "lucide-react";
export { MicOff } from "lucide-react";
export { Monitor } from "lucide-react";
export { MoreHorizontal } from "lucide-react";
export { Network } from "lucide-react";
export { Pause } from "lucide-react";
export { PauseCircle } from "lucide-react";
export { PanelRight } from "lucide-react";
export { Paperclip } from "lucide-react";
export { Pencil } from "lucide-react";
export { PencilLine } from "lucide-react";
export { Pin } from "lucide-react";
export { Play } from "lucide-react";
export { Plus } from "lucide-react";
export { Radio } from "lucide-react";
export { RefreshCw } from "lucide-react";
export { RotateCcw } from "lucide-react";
export { Save } from "lucide-react";
export { Scale } from "lucide-react";
export { Search } from "lucide-react";
export { Settings } from "lucide-react";
export { ShieldAlert } from "lucide-react";
export { ShieldCheck } from "lucide-react";
export { Sparkles } from "lucide-react";
export { Square } from "lucide-react";
export { Star } from "lucide-react";
export { Terminal } from "lucide-react";
export { Trash2 } from "lucide-react";
export { User } from "lucide-react";
export { UserPlus } from "lucide-react";
export { Users } from "lucide-react";
export { Volume2 } from "lucide-react";
export { VolumeX } from "lucide-react";
export { Wifi } from "lucide-react";
export { WifiOff } from "lucide-react";
export { Wrench } from "lucide-react";
export { X } from "lucide-react";
export { XCircle } from "lucide-react";
export { ChevronLeft } from "lucide-react";
```

**Expected reduction:** 150-300 KB from main bundle (icons.js chunk is 90 KB alone)

### 1.2 Enable React Compiler (Automatic Memoization)
```bash
# Install
bun add -D babel-plugin-react-compiler
```

```typescript
// vite.config.ts
import react from "@vitejs/plugin-react";

export default defineConfig({
  plugins: [
    react({
      babel: {
        plugins: [["babel-plugin-react-compiler", { target: "19" }]],
      },
    }),
  ],
});
```

**Impact:** Eliminates need for most `useMemo`/`useCallback` - reduces bundle size and improves runtime performance.

### 1.3 Migrate to Tailwind CSS v4
```bash
bun add -D tailwindcss@4 @tailwindcss/vite
```

```typescript
// vite.config.ts
import tailwindcss from "@tailwindcss/vite";

export default defineConfig({
  plugins: [tailwindcss(), react()],
});
```

```css
/* src/styles/globals.css - Replace entire file */
@import "tailwindcss";

@theme {
  --color-primary: #2563eb;
  --color-background: #f8fafc;
  --color-foreground: #0f172a;
  /* ... your existing theme values as CSS variables */
}
```

**Expected reduction:** 30-50% CSS bundle size (101 KB → ~50-70 KB)

---

## Phase 2: Code Splitting & Chunk Optimization (2-3 days, ~20-30% reduction)

### 2.1 Granular Route-Level Lazy Loading
Split the monolithic `ChatView` into per-section lazy loads:

```typescript
// App.tsx - Already good, but extend to all sections
const OverviewSection = lazy(() =>
  import("@/components/sections/OverviewSection").then(m => ({ default: m.OverviewSection }))
);
const WorkflowsSection = lazy(() =>
  import("@/components/sections/WorkflowsSection").then(m => ({ default: m.WorkflowsSection }))
);
// ... repeat for all 35+ sections
```

### 2.2 Optimize Manual Chunks Configuration
```typescript
// vite.config.ts - Enhanced chunking
build: {
  rollupOptions: {
    output: {
      manualChunks: {
        // Vendor chunks (stable, cached long-term)
        'react-vendor': ['react', 'react-dom', 'react-dom/client'],
        'router-vendor': ['react-router-dom'],
        'markdown-vendor': ['react-markdown', 'remark-gfm'],
        'icons-vendor': ['lucide-react'], // Only after Phase 1.1!
        
        // Feature chunks (loaded on demand)
        'chat-core': [
          '@/components/ChatView',
          '@/components/chat/ChatHeader',
          '@/components/chat/ComposerFooter',
          '@/components/Composer',
        ],
        'workspace-sections': [
          '@/components/sections/OverviewSection',
          '@/components/sections/WorkflowsSection',
          '@/components/sections/ProjectsSection',
          '@/components/sections/TeamOpsSection',
          '@/components/sections/CompanySection',
          '@/components/sections/MessagesSection',
          '@/components/sections/WarRoomSection',
          '@/components/sections/KanbanSection',
          '@/components/sections/SubagentsSection',
        ],
        'bot-features': [
          '@/components/bots/BotDetailView',
          '@/components/bots/BotGallery',
          '@/components/bots/BotDetailPanel',
        ],
        'agent-ui': [
          '@/components/agent-ui/SwarmBoard',
          '@/components/agent-ui/DelegationGraph',
          '@/components/agent-ui/AgentToolBlocks',
        ],
        'voice': [
          '@/components/VoiceControls',
          '@/lib/speech',
        ],
      },
    },
  },
}
```

### 2.3 Dynamic Imports for Heavy Libraries
```typescript
// Lazy-load heavy features only when used
const HeavyCharts = lazy(() => import("@/components/Charts").then(m => ({ default: m.Charts })));
const CodeEditor = lazy(() => import("@/components/CodeEditor").then(m => ({ default: m.CodeEditor })));
```

---

## Phase 3: Runtime Performance (1-2 weeks)

### 3.1 List Virtualization for Large Lists
**Target components:** ThreadSidebar, AgentRosterSidebar, MessagesSection, SubagentList

```bash
bun add react-window
bun add -D @types/react-window
```

```typescript
// components/ThreadSidebar.tsx - Virtualize thread list
import { FixedSizeList as List } from "react-window";

function ThreadSidebar({ threads, ... }) {
  const Row = ({ index, style }) => (
    <div style={style}>
      <ThreadRow thread={threads[index]} />
    </div>
  );

  return (
    <List
      height={window.innerHeight - 200}
      itemCount={threads.length}
      itemSize={60}
      width="100%"
    >
      {Row}
    </List>
  );
}
```

### 3.2 Virtualize Transcript/Message Rendering
```typescript
// components/MessageItem.tsx - Only render visible messages
import { VariableSizeList as List } from "react-window";

function Transcript({ messages }) {
  const Item = ({ index, style }) => (
    <div style={style}>
      <MessageItem message={messages[index]} />
    </div>
  );

  return (
    <List
      height={viewportHeight}
      itemCount={messages.length}
      itemSize={getItemSize}
      width="100%"
    >
      {Item}
    </List>
  );
}
```

### 3.3 Memoize Expensive Computations
```typescript
// Already using useMemo extensively, but verify:
// - Transcript search indexing (findTranscriptMatches)
// - Workspace content collection (collectWorkspaceContent)
// - Delegation graph computation (hasDelegationNesting)
// - Swarm board layout calculations
```

### 3.4 Reduce Re-renders with React Compiler
After Phase 1.2, audit and remove manual `useMemo`/`useCallback` where compiler handles it.

---

## Phase 4: Network & Loading Optimization (1-2 days)

### 4.1 Preload Critical Chunks
```typescript
// main.tsx - Preload next likely chunks
if ("requestIdleCallback" in window) {
  requestIdleCallback(() => {
    import("@/components/sections/OverviewSection");
    import("@/components/sections/WorkflowsSection");
  });
}
```

### 4.2 Service Worker for Offline Caching
```bash
bun add -D vite-plugin-pwa
```

```typescript
// vite.config.ts
import { VitePWA } from "vite-plugin-pwa";

export default defineConfig({
  plugins: [
    VitePWA({
      registerType: "autoUpdate",
      workbox: {
        globPatterns: ["**/*.{js,css,html,ico,png,svg,woff2}"],
        runtimeCaching: [
          {
            urlPattern: /^https:\/\/api\./,
            handler: "NetworkFirst",
            options: { cacheName: "api-cache", expiration: { maxEntries: 100 } },
          },
        ],
      },
    }),
  ],
});
```

### 4.3 Resource Hints in index.html
```html
<!-- index.html -->
<link rel="preconnect" href="https://api.yourdomain.com" crossorigin>
<link rel="dns-prefetch" href="https://cdn.yourdomain.com">
<link rel="preload" as="font" type="font/woff2" href="/fonts/inter-var.woff2" crossorigin>
```

---

## Phase 5: Advanced Optimizations (1-2 weeks)

### 5.1 Bundle Analysis & Monitoring
```bash
bun add -D rollup-plugin-visualizer
```

```typescript
// vite.config.ts
import { visualizer } from "rollup-plugin-visualizer";

export default defineConfig({
  plugins: [
    visualizer({
      open: true,
      gzipSize: true,
      brotliSize: true,
      filename: "bundle-report.html",
    }),
  ],
});
```

### 5.2 Remove Unused CSS with Tailwind v4
Tailwind v4's Oxide engine automatically purges unused utilities.

### 5.3 Optimize Font Loading
```css
/* globals.css */
@font-face {
  font-family: "Inter";
  src: url("/fonts/inter-var.woff2") format("woff2");
  font-display: swap;
  font-weight: 100 900;
}
```

### 5.4 Image Optimization
```bash
bun add -D @vitejs/plugin-basic-ssl sharp
```

```typescript
// vite.config.ts
import { defineConfig } from "vite";
import imagetools from "vite-imagetools";

export default defineConfig({
  plugins: [imagetools()],
});
```

---

## Implementation Priority Order

| Priority | Task | Effort | Impact | Dependencies |
|----------|------|--------|--------|--------------|
| 1 | Fix lucide-react imports | 4h | 🔥🔥🔥 30% JS reduction | None |
| 2 | Enable React Compiler | 2h | 🔥🔥 15% JS + runtime | None |
| 3 | Migrate to Tailwind v4 | 8h | 🔥🔥 40% CSS reduction | None |
| 4 | Granular route lazy loading | 16h | 🔥🔥 20% initial JS | Phase 1 |
| 5 | Optimize manualChunks | 4h | 🔥 15% chunk optimization | Phase 1, 4 |
| 6 | List virtualization | 24h | 🔥🔥 Runtime perf | None |
| 7 | Transcript virtualization | 16h | 🔥🔥 Runtime perf | None |
| 8 | Service Worker + PWA | 8h | 🔥 Repeat visits | None |
| 9 | Bundle analyzer + CI budgets | 4h | 🔥 Monitoring | All |

---

## Measurement & Validation

### Before/After Metrics to Track
```bash
# Run after each phase
bun run build
bun run check:bundle
```

**Target Metrics:**
| Metric | Current | Target (Phase 1-2) | Target (Full) |
|--------|---------|-------------------|---------------|
| Total JS (raw) | 3.5 MB | 2.0 MB | 1.2 MB |
| Total JS (gzipped) | 1.1 MB | 600 KB | 350 KB |
| Total CSS (raw) | 101 KB | 60 KB | 35 KB |
| Total CSS (gzipped) | 17 KB | 10 KB | 6 KB |
| Initial chunk (index.js) | 862 KB | 400 KB | 200 KB |
| Icons chunk | 90 KB | <5 KB | <5 KB |
| Time to Interactive | ~3s | ~1.5s | <1s |

### Performance Budget CI Gate
```json
// bundle-budget.json - Update after each phase
{
  "tolerance_bytes": 1024,
  "total_js": 2000000,
  "total_css": 60000,
  "chunks": { ... }
}
```

---

## Risk Mitigation

| Risk | Mitigation |
|------|------------|
| Tailwind v4 breaking changes | Test in branch; use `@tailwindcss/upgrade` tool |
| React Compiler instability | Enable only for production build initially |
| Virtualization breaking keyboard nav | Add `focus-visible` handling; test with screen readers |
| Chunk loading failures | Add error boundaries + retry logic per chunk |

---

## Rollout Strategy

1. **Week 1:** Phase 1 (Quick Wins) - Deploy to staging, validate
2. **Week 2:** Phase 2 (Code Splitting) - Deploy to staging, validate
3. **Week 3:** Phase 3 (Runtime) - Deploy to staging, validate with real data
4. **Week 4:** Phase 4-5 (Network + Advanced) - Full production rollout

Each phase should pass:
- `bun run verify` (typecheck + tests + bundle budget)
- `bun run test:e2e` (Playwright E2E)
- Manual smoke test of critical paths