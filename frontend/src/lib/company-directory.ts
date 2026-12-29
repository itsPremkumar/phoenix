/**
 * The one row shape both company directories render.
 *
 * Two registries exist and they stay separate on purpose: the core Company OS
 * directory (`GET /api/companies`, owner-scoped, ids like `co-…`) and the
 * workspace plugin directory
 * (`/api/plugins/phoenix.company.workspace/v1/companies`, slug-keyed). Their
 * ids do not match, so merging the reads would mis-join two different records.
 * Each view keeps exactly one list client; what is shared is the row an
 * operator reads (name, archetype, status) and how a status is toned.
 */

/** The fields both company directories display for a company. */
export interface CompanyDirectoryEntry {
  id: string;
  name: string;
  archetype: string;
  status: string;
}

function directoryEntry(
  id: string,
  name: string,
  archetype: string,
  status: string,
): CompanyDirectoryEntry {
  return { id, name, archetype, status };
}

/** Adapt a core Company OS summary (`company_id` / `state`). */
export function companyOsEntry(company: {
  company_id: string;
  name: string;
  archetype: string;
  state: string;
}): CompanyDirectoryEntry {
  return directoryEntry(company.company_id, company.name, company.archetype, company.state);
}

/** Adapt a workspace-plugin company summary (`id` / `status`). */
export function workspaceCompanyEntry(company: {
  id: string;
  name: string;
  archetype: string;
  status: string;
}): CompanyDirectoryEntry {
  return directoryEntry(company.id, company.name, company.archetype, company.status);
}

/**
 * Status tone shared by both directories.
 *
 * An unrecognised status is gray ("no claim"), never green: the two registries
 * can grow states independently, and an unknown state is not an active one.
 */
export function companyStatusTone(status: string): "green" | "amber" | "gray" {
  switch (status.toLowerCase()) {
    case "active":
    case "running":
      return "green";
    case "paused":
    case "draft":
      return "amber";
    default:
      return "gray";
  }
}
