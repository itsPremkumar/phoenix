type ProjectSectionReadFailureProps = {
  label: string;
  reason: string;
};

/** Show a project section's failed-read state while keeping its reason visible. */
export function ProjectSectionReadFailure({ label, reason }: ProjectSectionReadFailureProps) {
  return (
    <div className="rounded-lg border border-agent-status-error/40 bg-agent-status-error/5 px-2.5 py-2">
      <p className="text-xs font-semibold text-agent-status-error">{label} could not be read</p>
      <p className="text-xs text-agent-status-error/90 mt-0.5 break-words">{reason}</p>
    </div>
  );
}
