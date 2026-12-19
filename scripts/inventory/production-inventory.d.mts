/** Stable view of one repository inspection (only the fields consumers use). */
export interface RepositoryInspection {
  /** Hash over every verification input; null when the report could not be built. */
  verification_input_fingerprint: string | null;
  [key: string]: unknown;
}
/** Inspect the repository's production inventory. */
export function inspectRepository(
  root?: string,
  options?: { noCargo?: boolean },
): RepositoryInspection;
