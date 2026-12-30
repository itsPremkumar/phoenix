// The shared design primitives. Every component renders `data-slot` on its
// root, speaks the `agent-*` semantic tokens, and keeps its prop types here so
// a consumer imports both the component and its contract from one place.

export type { BadgeProps, BadgeTone } from "./Badge";
export { Badge } from "./Badge";
export type { ButtonProps, ButtonSize, ButtonVariant } from "./Button";
export { Button } from "./Button";
export type { SearchFieldProps } from "./SearchField";
export { SearchField } from "./SearchField";
export type { StatusBadgeProps } from "./StatusBadge";
export { StatusBadge } from "./StatusBadge";
export type { StatusDotProps, StatusDotStatus } from "./StatusDot";
export { StatusDot } from "./StatusDot";
export type { TabItem, TabsProps } from "./Tabs";
export { TabCount, Tabs } from "./Tabs";
export type { ToolbarProps } from "./Toolbar";
export { Toolbar } from "./Toolbar";
