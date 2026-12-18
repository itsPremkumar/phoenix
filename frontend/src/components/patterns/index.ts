// The shared page patterns: the layer above the primitives and below the
// views. Every component renders `data-slot` on its root, speaks the `agent-*`
// semantic tokens, and keeps its prop types here so a consumer imports both
// the component and its contract from one place.

export { PageHeader } from "./PageHeader";
export type { PageHeaderProps } from "./PageHeader";

export { PageTabs, pageTabIds } from "./PageTabs";
export type { PageTabItem, PageTabsProps } from "./PageTabs";

export { MasterDetail } from "./MasterDetail";
export type { MasterDetailProps } from "./MasterDetail";

export { SettingsCard, SettingsRow } from "./SettingsCard";
export type { SettingsCardProps, SettingsRowProps } from "./SettingsCard";

export { AttentionList } from "./AttentionList";
export type { AttentionItem, AttentionListProps } from "./AttentionList";

export { DataTablePage } from "./DataTablePage";
export type { DataColumn, DataTablePageProps } from "./DataTablePage";

export { StateBoundary } from "./StateBoundary";
export type { StateBoundaryProps } from "./StateBoundary";
