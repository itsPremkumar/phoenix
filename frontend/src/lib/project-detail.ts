import type {
  InspectorSection,
  ProjectConstitution,
  ProjectDecision,
  ProjectEvent,
  ProjectPendingWork,
  ProjectStateDigest,
} from "./project-inspector";
import {
  captureProjectSection,
  readProjectConstitution,
  readProjectDecisions,
  readProjectEvents,
  readProjectPendingWork,
  readProjectStateDigest,
} from "./project-inspector";

export type {
  ProjectConstitution,
  ProjectDecision,
  ProjectEvent,
  ProjectPendingWork,
  ProjectStateDigest,
} from "./project-inspector";

export type DetailSection<T> = InspectorSection<T>;

/** Everything one project answered, plus the reason for anything it did not. */
export interface ProjectDetail {
  state: DetailSection<ProjectStateDigest>;
  decisions: DetailSection<ProjectDecision[]>;
  events: DetailSection<ProjectEvent[]>;
  pending: DetailSection<ProjectPendingWork>;
  constitution: DetailSection<ProjectConstitution>;
  /** True when at least one section failed, so the panel can say so up front. */
  partial: boolean;
}

export function fetchProjectStateDigest(
  projectId: string,
): Promise<DetailSection<ProjectStateDigest>> {
  return captureProjectSection(() => readProjectStateDigest(projectId));
}

export function fetchProjectDecisions(
  projectId: string,
): Promise<DetailSection<ProjectDecision[]>> {
  return captureProjectSection(() => readProjectDecisions(projectId));
}

export function fetchProjectEvents(projectId: string): Promise<DetailSection<ProjectEvent[]>> {
  return captureProjectSection(() => readProjectEvents(projectId));
}

export function fetchProjectPendingWork(
  projectId: string,
): Promise<DetailSection<ProjectPendingWork>> {
  return captureProjectSection(() => readProjectPendingWork(projectId));
}

export function fetchProjectConstitution(
  projectId: string,
): Promise<DetailSection<ProjectConstitution>> {
  return captureProjectSection(async () => {
    const constitution = await readProjectConstitution(projectId);
    return {
      present: constitution.present,
      markdown: constitution.markdown ?? null,
      template: constitution.template ?? "",
    };
  });
}

/** Read every section at once and retain the partial results independently. */
export async function fetchProjectDetail(projectId: string): Promise<ProjectDetail> {
  const [state, decisions, events, pending, constitution] = await Promise.all([
    fetchProjectStateDigest(projectId),
    fetchProjectDecisions(projectId),
    fetchProjectEvents(projectId),
    fetchProjectPendingWork(projectId),
    fetchProjectConstitution(projectId),
  ]);
  const sections = [state, decisions, events, pending, constitution];
  return {
    state,
    decisions,
    events,
    pending,
    constitution,
    partial: sections.some((result) => result.status === "error"),
  };
}
