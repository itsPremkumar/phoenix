/**
 * Reusable facade for workspace view identifiers.
 *
 * `lib/workspace-view.ts` already owns the canonical id list (and a unit test
 * pins it against the nav tabs). This module is an additive, named API so new
 * code can import view ids from one documented place without changing any
 * existing import. No ids are removed or redefined here.
 */
import { WORKSPACE_VIEW_IDS as ids } from "../workspace-view";

export {
  WORKSPACE_VIEW_IDS,
  isWorkspaceView,
  workspaceViewFromSearch,
  workspaceViewUrl,
} from "../workspace-view";
export type { WorkspaceView } from "../workspace-view";

/** Total number of declared views — useful for diagnostics and tests. */
export const WORKSPACE_VIEW_COUNT = ids.length;
