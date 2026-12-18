// The shared design primitives. Every component renders `data-slot` on its
// root, speaks the `agent-*` semantic tokens, and keeps its prop types here so
// a consumer imports both the component and its contract from one place.

export { Badge } from "./Badge";
export type { BadgeProps, BadgeTone } from "./Badge";

export { Button } from "./Button";
export type { ButtonProps, ButtonSize, ButtonVariant } from "./Button";

export { SearchField } from "./SearchField";
export type { SearchFieldProps } from "./SearchField";

export { StatusBadge } from "./StatusBadge";
export type { StatusBadgeProps } from "./StatusBadge";

export { StatusDot } from "./StatusDot";
export type { StatusDotProps, StatusDotStatus } from "./StatusDot";

export { Tabs, TabCount } from "./Tabs";
export type { TabItem, TabsProps } from "./Tabs";

export { Toolbar } from "./Toolbar";
export type { ToolbarProps } from "./Toolbar";
