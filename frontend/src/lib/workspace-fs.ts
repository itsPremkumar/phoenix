// Typed client for the local-workspace folder routes (`/api/workspace/fs/*`).
//
// Every path is resolved server-side through the jailed workspace roots, so
// the picker can never reach outside the operator's configured folders. Reads
// and writes fail loudly rather than silently shrinking to an empty answer.

import { get, send } from "./http";

export interface FsEntry {
  name: string;
  kind: string;
  is_dir: boolean;
}

export interface FsListResult {
  path: string;
  entries: FsEntry[];
  count: number;
  truncated: boolean;
}

export interface FsValidateResult {
  path: string;
  exists: boolean;
  readable: boolean;
  writable: boolean;
  inside_root: boolean;
  canonical: string;
  read_only_mode: boolean;
}

/** One level of a directory inside the allowed workspace roots. */
export async function listWorkspaceDir(path?: string, max = 500): Promise<FsListResult> {
  const query = new URLSearchParams();
  if (path?.trim()) query.set("path", path.trim());
  query.set("max", String(max));
  return get<FsListResult>(`/workspace/fs/list?${query.toString()}`);
}

/** Validate a candidate project folder before saving it. */
export async function validateWorkspacePath(path: string): Promise<FsValidateResult> {
  return send<FsValidateResult>(`/workspace/fs/validate`, "POST", { path: path.trim() });
}

/** Read one bounded text file. */

/** Write one text file (refused server-side in read_only installations). */

/** Create a folder inside an allowed root. */
export async function createWorkspaceDir(path: string): Promise<void> {
  await send(`/workspace/fs/mkdir`, "POST", { path: path.trim() });
}
