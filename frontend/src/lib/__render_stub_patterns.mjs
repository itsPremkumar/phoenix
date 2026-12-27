
import { createElement as h } from "file:///C:/Users/PREM%20KUMAR/Videos/phoenix/frontend/node_modules/react/index.js";
export function PageHeader(props) {
  return h("div", { "data-stub": "page-header" }, props.title, props.description, props.actions, props.tabs);
}
export function PageTabs(props) {
  return h("div", { role: "tablist", "aria-label": props["aria-label"] },
    props.items.map((item) => h("button", {
      key: item.id,
      type: "button",
      role: "tab",
      "aria-selected": item.id === props.value,
      disabled: item.disabled,
    }, item.label, typeof item.count === "number" ? h("span", null, String(item.count)) : null)));
}
export function StateBoundary(props) {
  if (props.error !== null && props.error !== undefined) return h("div", { role: "alert" }, props.error);
  if (props.loading) return h("div", { "aria-busy": "true" }, props.skeleton ?? null);
  if (props.empty) return h("div", null, props.emptyState ?? null);
  return h("div", null, props.children);
}
export function SettingsCard(props) {
  return h("section", null, h("h2", null, props.title), props.description ?? null, props.children, props.footer ?? null);
}
export function SettingsRow(props) {
  return h("div", null, h("span", null, props.label), props.description ?? null, props.children);
}
