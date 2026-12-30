// The shared page patterns: the layer above the primitives and below the
// views. Every component renders `data-slot` on its root, speaks the `agent-*`
// semantic tokens, and keeps its prop types here so a consumer imports both
// the component and its contract from one place.

export type { AttentionItem, AttentionListProps } from "./AttentionList";
export { AttentionList } from "./AttentionList";
export type { DataColumn, DataTablePageProps } from "./DataTablePage";
export { DataTablePage } from "./DataTablePage";
export type { MasterDetailProps } from "./MasterDetail";
export { MasterDetail } from "./MasterDetail";
export type { PageHeaderProps } from "./PageHeader";
export { PageHeader } from "./PageHeader";
export type { PageTabItem, PageTabsProps } from "./PageTabs";
export { PageTabs, pageTabIds } from "./PageTabs";
export type { SettingsCardProps, SettingsRowProps } from "./SettingsCard";
export { SettingsCard, SettingsRow } from "./SettingsCard";
export type { StateBoundaryProps } from "./StateBoundary";
export { StateBoundary } from "./StateBoundary";
