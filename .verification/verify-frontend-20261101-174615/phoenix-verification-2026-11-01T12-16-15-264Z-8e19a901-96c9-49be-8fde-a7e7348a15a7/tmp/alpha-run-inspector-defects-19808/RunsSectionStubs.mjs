
const marker = (name) => function Stub() {
  return { $$typeof: Symbol.for("react.transitional.element"), type: "div", key: null, ref: null, props: { "data-stub": name }, _owner: null };
};
export const RunInspectorSection = marker("RunInspectorSection");
export const RunUsagePanel = marker("RunUsagePanel");
export const RunReplayControls = marker("RunReplayControls");
