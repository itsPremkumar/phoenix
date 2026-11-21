/**
 * Pure helpers for Kanban company/project scoping.
 *
 * The rule they encode: a project is the source of truth for its company.
 * A project under a company forces that company; a standalone project implies
 * no company. Keeping this in a dependency-free module makes the behavior
 * unit-testable without rendering React.
 */

export interface ScopeProject {
  id: string;
  name: string;
  companyId?: string | null;
}

/** The company a project implies, or null for a standalone/unknown project. */
export function companyForProject(
  projectId: string | null | undefined,
  projects: readonly ScopeProject[],
): string | null {
  if (!projectId) return null;
  return projects.find((project) => project.id === projectId)?.companyId ?? null;
}

/** Projects offered while a company is selected. */
export function projectsForCompany(
  companyId: string | null,
  projects: readonly ScopeProject[],
): ScopeProject[] {
  return projects.filter((project) => (project.companyId ?? null) === companyId);
}

/**
 * Whether a project is compatible with a (possibly cleared) company.
 * Used when the operator changes the company directly: a project owned by a
 * different company — or any project at all when the company is cleared —
 * must be dropped from the card.
 */
export function projectFitsCompany(
  projectCompany: string | null,
  company: string | null,
): boolean {
  return company === null ? projectCompany === null : projectCompany === company;
}
