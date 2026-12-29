import { lucideReactUrl as lucide } from "../support/lucide-entry.mjs";
import {
  jsxRuntimeUrls as jsxRuntime,
  makeTranspiledModuleHarness,
  resolvePackageUrl as resolveUrl,
} from "./transpiled-module-harness.mjs";

export { jsxRuntime, resolveUrl };

/** Common identity and usage fields from the inspector's representative success run. */
export const RUN_INSPECTOR_SUCCESS_BASE = {
  run_id: "e528f5a6-2c82-4959-aafd-a73da0996468",
  thread_id: "c10110de-79ae-4f88-8049-2b50c3436e82",
  assistant_id: "lead_agent",
  status: "success",
  metadata: { alpha_trace_id: "4e22ce768efb4ba8853515995cb95341" },
  created_at: "2026-09-28T15:07:39.158838+00:00",
  updated_at: "2026-09-28T15:08:30.372347+00:00",
  model: "alpha-free",
  error: null,
  total_input_tokens: 52992,
  total_output_tokens: 252,
  total_tokens: 53244,
  llm_call_count: 2,
  lead_agent_tokens: 53244,
  subagent_tokens: 0,
  middleware_tokens: 0,
  message_count: 4,
  stop_reason: null,
};

/** Canonical module specifiers for the inspector section's rendered tests. */
function runInspectorSectionSpecifiers({
  react = jsxRuntime.react,
  lucide,
  http,
  time,
  jsonPreview,
  runs,
  inspector,
  picker,
  contextWindow,
  ui,
  patterns,
  toolPill,
  timeline,
}) {
  return {
    ...jsxRuntime,
    react,
    "lucide-react": lucide,
    "@/lib/http": http,
    "@/lib/time": time,
    "@/lib/json-preview": jsonPreview,
    "@/lib/runs": runs,
    "@/lib/runs-inspector": inspector,
    "@/lib/runs-inspector-picker": picker,
    "@/lib/context-window": contextWindow,
    "@/components/ui": ui,
    "@/components/patterns": patterns,
    "@/components/ToolPill": toolPill,
    "./RunInspectorTimeline": timeline,
  };
}

/** Temp-dir transpile harness used by the run-inspector unit suites. */
export function makeHarness(baseUrl, outName) {
  return makeTranspiledModuleHarness(baseUrl, outName);
}

/** Route a stub by path suffix; anything else fails loudly. */
export function makeRoute(setHttpHandler) {
  return (table) => {
    const calls = [];
    setHttpHandler((path, method) => {
      calls.push(`${method} ${path}`);
      for (const [suffix, value] of Object.entries(table)) {
        if (path.endsWith(suffix)) return typeof value === "function" ? value(path) : value;
      }
      throw new Error(`unexpected request: ${method} ${path}`);
    });
    return calls;
  };
}

// Mirrors `api-client.ts`: a non-2xx becomes an error carrying the Gateway's
// own `detail`, so assertions test the real failure surface.
export const HTTP_STUB = `
let handler = (path) => { throw new Error("no stub response configured for " + path); };
export function setHttpHandler(fn) { handler = fn; }
export function setHttpFailure(status, detail) {
  handler = () => { throw new ApiError(status, "Request failed (HTTP " + status + ")." + (detail ? " " + detail : "")); };
}
export async function get(path) { return handler(path, "GET", undefined); }
export async function send(path, method, payload) { return handler(path, method, payload); }
export class ApiError extends Error {
  constructor(status, message) { super(message); this.status = status; }
}
export function errMsg(err) { return err instanceof Error ? err.message : "Something went wrong."; }
export function pick(obj, keys, fallback) {
  if (obj && typeof obj === "object") {
    for (const k of keys) { if (obj[k] !== undefined && obj[k] !== null) return obj[k]; }
  }
  return fallback;
}
export function asList(body, keys) {
  if (Array.isArray(body)) return body;
  for (const k of keys) { if (body && typeof body === "object" && Array.isArray(body[k])) return body[k]; }
  return [];
}
export const DEFAULT_TIMEOUT_MS = 60000;
export const GATEWAY_BASE = "/api";
`;

// UI primitives import browser focus/scroll helpers. Server-rendered markup
// tests do not exercise those effects, so emit explicit no-op hooks rather
// than leaving the `@/lib/a11y` alias unresolved.
export const A11Y_STUB = `export function useFocusTrap() {} export function useScrollLock() {}`;

export const TABS_STUB = `export const TAB_FOCUS = ""; export const TAB_DISABLED = ""; export function TabCount(props) { return props.count; }`;

// Stand-in for the `@/components/patterns` barrel. Renders the slots the
// inspector passes so rendered assertions can still see them.
export const PATTERNS_STUB = `
const el = (type, props) => ({ $$typeof: Symbol.for("react.transitional.element"), type, key: null, ref: null, props, _owner: null });
export function PageHeader(props) {
  return el("header", { "data-stub": "page-header", children: [props.title, props.description, props.badge, props.actions, props.tabs] });
}
export function PageTabs(props) {
  return el("div", {
    role: "tablist",
    "aria-label": props["aria-label"],
    "data-items": props.items.map((item) => item.label).join("|"),
    "data-value": props.value,
    children: props.items.map((item) => el("button", { key: item.id, type: "button", role: "tab", "aria-selected": item.id === props.value, children: item.label })),
  });
}
export function pageTabIds(base, id) {
  return { tab: base + "-tab-" + id, panel: base + "-panel-" + id };
}
export function StateBoundary(props) {
  if (props.error !== null && props.error !== undefined) return el("div", { role: "alert", "data-state": "error", children: props.error });
  if (props.loading) return el("div", { "data-state": "loading", "aria-busy": "true", children: props.skeleton ?? null });
  if (props.empty) return el("div", { "data-state": "empty", children: props.emptyState ?? null });
  return el("div", { "data-state": "ready", children: props.children });
}
export function SettingsCard(props) {
  return el("section", { "data-stub": "settings-card", children: [props.title, props.description, props.footer, props.children] });
}
`;

// The picker suite pins a pure derivation and must fail if it ever starts
// making a request. Keeping that stricter transport beside the shared graph
// avoids a second copy of the transpiler and module-resolution harness.
export const NO_REQUEST_HTTP_STUB = `
export function setHttpHandler() {}
export async function get(path) { throw new Error("the picker filter makes no request, but " + path + " was fetched"); }
export async function send(path) { throw new Error("the picker filter makes no request, but " + path + " was sent"); }
export class ApiError extends Error { constructor(status, message) { super(message); this.status = status; } }
export function errMsg(err) { return err instanceof Error ? err.message : "Something went wrong."; }
export function pick(obj, keys, fallback) { return fallback; }
export function asList(body) { return Array.isArray(body) ? body : []; }
export const DEFAULT_TIMEOUT_MS = 60000;
export const GATEWAY_BASE = "/api";
`;

/**
 * Build the real data-module graph shared by the run-inspector suites.
 *
 * Each suite still owns its own transport responses and assertions. This
 * factory only wires the same client modules to the same transpiled siblings,
 * so a dependency change is reflected consistently in all three suites.
 */
export async function makeRunInspectorDataHarness(baseUrl, outName, httpStub = HTTP_STUB) {
  const harness = makeHarness(baseUrl, outName);
  const { compile, emit, loadFile } = harness;
  const httpRef = emit("http", httpStub);
  const { setHttpHandler, setHttpFailure } = await loadFile("http");
  const route = makeRoute(setHttpHandler);

  const sseLinesRef = emit("sse-lines", compile("../../src/lib/sse-lines.ts"));
  const sseRef = emit(
    "sse-reducer",
    compile("../../src/lib/sse-reducer.ts", { specifiers: { "./sse-lines": sseLinesRef } }),
  );
  const runUsageRef = emit("run-usage", compile("../../src/lib/run-usage.ts"));
  const runsRef = emit(
    "runs",
    compile("../../src/lib/runs.ts", {
      specifiers: { "./http": httpRef, "./run-usage": runUsageRef },
    }),
  );
  const inspectorRef = emit(
    "runs-inspector",
    compile("../../src/lib/runs-inspector.ts", {
      specifiers: {
        "./http": httpRef,
        "./runs": runsRef,
        "./run-usage": runUsageRef,
        "./sse-reducer": sseRef,
      },
    }),
  );
  const pickerRef = emit(
    "runs-inspector-picker",
    compile("../../src/lib/runs-inspector-picker.ts", {
      specifiers: { "./runs-inspector": inspectorRef },
    }),
  );
  const timelineModuleRef = emit(
    "runs-inspector-timeline",
    compile("../../src/lib/runs-inspector-timeline.ts", {
      specifiers: { "./runs-inspector": inspectorRef, "./runs": runsRef },
    }),
  );
  const contextWindowRef = emit(
    "context-window",
    compile("../../src/lib/context-window.ts", { specifiers: { "./http": httpRef } }),
  );
  const inspector = await loadFile("runs-inspector");
  const picker = await loadFile("runs-inspector-picker");

  return {
    ...harness,
    contextWindowRef,
    httpRef,
    inspector,
    inspectorRef,
    picker,
    pickerRef,
    route,
    runUsageRef,
    runsRef,
    setHttpFailure,
    setHttpHandler,
    sseLinesRef,
    sseRef,
    timelineModuleRef,
  };
}

/** Build the shared rendered-component graph on top of the real data graph. */
export async function makeRunInspectorComponentHarness(baseUrl, outName) {
  const data = await makeRunInspectorDataHarness(baseUrl, outName);
  const {
    compile,
    emit,
    loadFile,
    httpRef,
    runsRef,
    inspectorRef,
    pickerRef,
    timelineModuleRef,
    contextWindowRef,
  } = data;

  const uiCatalogRef = emit(
    "ui-catalog",
    compile("../../src/lib/ui-catalog.ts", { specifiers: { "lucide-react": lucide } }),
  );
  const timeRef = emit("time", compile("../../src/lib/time.ts"));
  const jsonPreviewRef = emit("json-preview", compile("../../src/lib/json-preview.ts"));
  const apiEnvelopeRef = emit("api-envelope", compile("../../src/lib/api-envelope.ts"));
  const a11yRef = emit("a11y", A11Y_STUB);
  const tabsRef = emit("tabs", TABS_STUB);
  const patternsRef = emit("patterns", PATTERNS_STUB);
  const uiRef = emit(
    "ui",
    compile("../../src/components/ui.tsx", {
      jsx: true,
      specifiers: { ...jsxRuntime, "@/lib/a11y": a11yRef, "./primitives/Tabs": tabsRef },
    }),
  );
  const toolPillRef = emit(
    "ToolPill",
    compile("../../src/components/ToolPill.tsx", {
      jsx: true,
      specifiers: {
        ...jsxRuntime,
        "lucide-react": lucide,
        "@/lib/ui-catalog": uiCatalogRef,
        "@/lib/api-envelope": apiEnvelopeRef,
      },
    }),
  );
  const timelineRef = emit(
    "RunInspectorTimeline",
    compile("../../src/components/sections/RunInspectorTimeline.tsx", {
      jsx: true,
      specifiers: {
        ...jsxRuntime,
        "lucide-react": lucide,
        "@/lib/http": httpRef,
        "@/lib/time": timeRef,
        "@/lib/json-preview": jsonPreviewRef,
        "@/lib/runs": runsRef,
        "@/lib/runs-inspector": inspectorRef,
        "@/lib/runs-inspector-timeline": timelineModuleRef,
        "@/components/ui": uiRef,
      },
    }),
  );
  const sectionSpecifiers = (react = jsxRuntime.react) =>
    runInspectorSectionSpecifiers({
      react,
      lucide,
      http: httpRef,
      time: timeRef,
      jsonPreview: jsonPreviewRef,
      runs: runsRef,
      inspector: inspectorRef,
      picker: pickerRef,
      contextWindow: contextWindowRef,
      ui: uiRef,
      patterns: patternsRef,
      toolPill: toolPillRef,
      timeline: timelineRef,
    });
  const runInspectorSectionRef = emit(
    "RunInspectorSection",
    compile("../../src/components/sections/RunInspectorSection.tsx", {
      jsx: true,
      specifiers: sectionSpecifiers(),
    }),
  );
  const section = await loadFile("RunInspectorSection");
  const { RunInspectorTimeline } = await loadFile("RunInspectorTimeline");
  const { createElement } = await import(jsxRuntime.react);
  const { renderToStaticMarkup } = await import(resolveUrl("react-dom/server"));

  return {
    ...data,
    ...section,
    a11yRef,
    apiEnvelopeRef,
    jsonPreviewRef,
    jsxRuntime,
    lucide,
    patternsRef,
    renderToStaticMarkup,
    resolveUrl,
    runInspectorSectionRef,
    sectionSpecifiers,
    RunInspectorTimeline,
    timelineRef,
    createElement,
    timeRef,
    toolPillRef,
    uiCatalogRef,
    uiRef,
  };
}
