/**
 * The workspace section registry: one lazy loader per view.
 *
 * This module is the only place that imports a section component. It is kept
 * apart from `workspace-view.ts` on purpose: sections import that module's
 * metadata and URL helpers, so while the loaders lived beside the helpers
 * `workspace-view.ts` imported every section and every section imported it
 * back. That hub made Vite free to evaluate the helper module before one of
 * its own imports was initialized (the classic circular-import
 * `undefined`/TDZ bug). Splitting the loaders out leaves `workspace-view.ts`
 * a leaf of metadata and helpers, and this module depends on it one way only.
 *
 * The imports stay dynamic (`import()`), so the layering rule that `src/lib`
 * must not statically import UI components still holds: these are code
 * splitting boundaries, not static couplings.
 */
import type { LooseComponent } from "./dynamic";
import type { WorkspaceView } from "./workspace-view";

/**
 * One section's on-demand loader.
 *
 * Sections take heterogeneous props (the registry stores them untyped and the
 * shell passes each view's own), so the loaded default is the same
 * {@link LooseComponent} boundary `dynamic.ts` accepts.
 */
type SectionLoader = () => Promise<{ default: LooseComponent }>;

/**
 * Every non-chat view's section loader, keyed by view id.
 *
 * `chat` has no entry: the chat column is the shell itself and `ChatView`
 * renders it directly. `WorkspaceSections` derives one dynamic component per
 * entry, and `workspace-view-registry.test.mjs` pins that the ids here cover
 * exactly the views in `VIEW_REGISTRY` minus `chat`, each loading one distinct
 * section module.
 */
export const SECTION_LOADERS: Partial<Record<WorkspaceView, SectionLoader>> = {
  overview: () =>
    import("@/components/sections/OverviewSection").then((m) => ({ default: m.OverviewSection })),
  warroom: () =>
    import("@/components/sections/WarRoomSection").then((m) => ({ default: m.WarRoomSection })),
  deliberation: () =>
    import("@/components/sections/WarRoomRunsSection").then((m) => ({
      default: m.WarRoomRunsSection,
    })),
  bots: () =>
    import("@/components/sections/BotOpsSection").then((m) => ({ default: m.BotOpsSection })),
  company: () =>
    import("@/components/sections/CompanySection").then((m) => ({ default: m.CompanySection })),
  messages: () =>
    import("@/components/sections/MessagesSection").then((m) => ({ default: m.MessagesSection })),
  peers: () =>
    import("@/components/sections/PeerNetworkSection").then((m) => ({
      default: m.PeerNetworkSection,
    })),
  "external-alpha": () =>
    import("@/components/sections/ExternalAlphaSection").then((m) => ({
      default: m.ExternalAlphaSection,
    })),
  kanban: () =>
    import("@/components/sections/KanbanSection").then((m) => ({ default: m.KanbanSection })),
  runs: () => import("@/components/sections/RunsSection").then((m) => ({ default: m.RunsSection })),
  "run-inspector": () =>
    import("@/components/sections/RunInspectorSection").then((m) => ({
      default: m.RunInspectorSection,
    })),
  files: () =>
    import("@/components/sections/FilesSection").then((m) => ({ default: m.FilesSection })),
  scheduled: () =>
    import("@/components/sections/ScheduledSection").then((m) => ({ default: m.ScheduledSection })),
  subagents: () =>
    import("@/components/sections/SubagentsSection").then((m) => ({ default: m.SubagentsSection })),
  skills: () =>
    import("@/components/sections/SkillsSection").then((m) => ({ default: m.SkillsSection })),
  memory: () =>
    import("@/components/sections/MemorySection").then((m) => ({ default: m.MemorySection })),
  projects: () =>
    import("@/components/sections/ProjectsSection").then((m) => ({ default: m.ProjectsSection })),
  dashboard: () =>
    import("@/components/sections/DashboardSection").then((m) => ({ default: m.DashboardSection })),
  agents: () =>
    import("@/components/sections/AgentsSection").then((m) => ({ default: m.AgentsSection })),
  vitals: () =>
    import("@/components/sections/VitalsSection").then((m) => ({ default: m.VitalsSection })),
  team: () =>
    import("@/components/sections/TeamOpsSection").then((m) => ({ default: m.TeamOpsSection })),
  channels: () =>
    import("@/components/sections/ChannelsSection").then((m) => ({ default: m.ChannelsSection })),
  workforce: () =>
    import("@/components/sections/WorkforceSection").then((m) => ({ default: m.WorkforceSection })),
  system: () =>
    import("@/components/sections/SystemSection").then((m) => ({ default: m.SystemSection })),
  integration: () =>
    import("@/components/sections/IntegrationSection").then((m) => ({
      default: m.IntegrationSection,
    })),
  settings: () =>
    import("@/components/sections/SettingsSection").then((m) => ({ default: m.SettingsSection })),
  workflows: () =>
    import("@/components/sections/WorkflowsSection").then((m) => ({ default: m.WorkflowsSection })),
  forge: () =>
    import("@/components/sections/ForgeSection").then((m) => ({ default: m.ForgeSection })),
  supervisor: () =>
    import("@/components/sections/SupervisorSection").then((m) => ({
      default: m.SupervisorSection,
    })),
  protocols: () =>
    import("@/components/sections/ProtocolsSection").then((m) => ({ default: m.ProtocolsSection })),
  apex: () => import("@/components/sections/ApexSection").then((m) => ({ default: m.ApexSection })),
  intelligence: () =>
    import("@/components/sections/IntelligenceSection").then((m) => ({
      default: m.IntelligenceSection,
    })),
  "execution-modes": () =>
    import("@/components/sections/ExecutionModesSection").then((m) => ({
      default: m.ExecutionModesSection,
    })),
  "harness-lab": () =>
    import("@/components/sections/HarnessLabSection").then((m) => ({
      default: m.HarnessLabSection,
    })),
  proactive: () =>
    import("@/components/sections/ProactiveSection").then((m) => ({ default: m.ProactiveSection })),
  utilities: () =>
    import("@/components/sections/UtilitiesSection").then((m) => ({ default: m.UtilitiesSection })),
  "runtime-config": () =>
    import("@/components/sections/RuntimeConfigSection").then((m) => ({
      default: m.RuntimeConfigSection,
    })),
  completion: () =>
    import("@/components/sections/CompletionSection").then((m) => ({
      default: m.CompletionSection,
    })),
  mods: () => import("@/components/sections/ModsSection").then((m) => ({ default: m.ModsSection })),
  sentinel: () =>
    import("@/components/sections/SentinelSection").then((m) => ({ default: m.SentinelSection })),
  effects: () =>
    import("@/components/sections/EffectsSection").then((m) => ({ default: m.EffectsSection })),
  reliability: () =>
    import("@/components/sections/ReliabilitySection").then((m) => ({
      default: m.ReliabilitySection,
    })),
};
