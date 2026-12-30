/**
 * Surface requests: one one-shot request per destination, each with a nonce.
 *
 * Responsibility: own the requests that open a project's full read, a
 * project's board, one bot's board lane, a message room, a company, and an
 * employee's bot profile. A request is state the shell owns (the target
 * section lives in another view), and the nonce makes a repeat request for the
 * surface already open a new event instead of a no-op. The sections that
 * consume the requests acknowledge them, so a request never re-fires on the
 * next mount.
 */

import type { Dispatch, SetStateAction } from "react";
import { useRef, useState } from "react";
import type { InspectorTab } from "@/lib/project-hub";
import type { WorkspaceView } from "@/lib/workspace-view";
import type { BotProfile } from "@/types/bots";

export interface SurfaceRequestsOptions {
  /** Switch the visible section (and its URL) when a request opens a surface. */
  setView: (next: WorkspaceView, explicit?: Readonly<Record<string, string>>) => void;
  /** The roster the employee-bot link resolves against. */
  bots: BotProfile[];
  /** The Bots view's tab and the profile its drawer shows. */
  setBotsTab: Dispatch<SetStateAction<"profiles" | "ops">>;
  setInspectedBot: Dispatch<SetStateAction<BotProfile | null>>;
  /** The transient notice line: an unknown employee handle reports there. */
  setNotice: Dispatch<SetStateAction<string | null>>;
}

type OneShotSurfaceRequest<T extends object> = T & { nonce: number };

/** Give each destination request a monotonically increasing acknowledgement id. */
function useOneShotSurfaceRequest<T extends object>() {
  const [request, setRequest] = useState<OneShotSurfaceRequest<T> | null>(null);
  const nonceRef = useRef(0);

  const requestOnce = (payload: T) => {
    nonceRef.current += 1;
    setRequest({ ...payload, nonce: nonceRef.current });
  };

  return { request, setRequest, requestOnce };
}

type CompanyOpenPanel =
  "overview" | "workforce" | "work" | "projects" | "groups" | "budget" | "loop" | "approvals";

/**
 * The one-shot requests and the handlers that write them. Every request is
 * returned with its setter because the target sections both read the request
 * and clear it through the acknowledgement.
 */
export function useSurfaceRequests({
  setView,
  bots,
  setBotsTab,
  setInspectedBot,
  setNotice,
}: SurfaceRequestsOptions) {
  const openOneShotSurface = <T extends object>(
    requestOnce: (payload: T) => void,
    payload: T,
    view: WorkspaceView,
    params?: Readonly<Record<string, string>>,
  ) => {
    requestOnce(payload);
    setView(view, params);
  };

  const {
    request: projectDetailRequest,
    setRequest: setProjectDetailRequest,
    requestOnce: requestProjectDetail,
  } = useOneShotSurfaceRequest<{
    projectId: string;
    /**
     * The inspector tab a caller asked for, when it named one.
     *
     * The sidebar's project menu uses this so "Knowledge" can land on the
     * project's memory tab instead of its overview — a project's memory is
     * project-scoped, while the workspace Memory view is scoped to the
     * conversation, so the two are not interchangeable.
     */
    tab?: InspectorTab | undefined;
  }>();
  const openProjectDetails = (projectId: string, tab?: InspectorTab) =>
    openOneShotSurface(requestProjectDetail, { projectId, tab }, "projects", {
      project: projectId,
    });
  /**
   * One-shot request to open ONE project's board in the Kanban view.
   *
   * The board is shared across projects, so a bare view switch would land on
   * every project at once and the operator would have to re-pick the filter.
   * `KanbanSection` consumes this and clears it through the acknowledgement,
   * the same discipline as `projectDetailRequest`: a request left standing
   * re-fires on every later mount of the view.
   */
  const {
    request: projectBoardRequest,
    setRequest: setProjectBoardRequest,
    requestOnce: requestProjectBoard,
  } = useOneShotSurfaceRequest<{ projectId: string }>();
  const openProjectBoard = (projectId: string) =>
    openOneShotSurface(requestProjectBoard, { projectId }, "kanban", { project: projectId });
  /**
   * One-shot request to open the board ALREADY filtered to one bot's cards —
   * a bot page's "open their board" lands on THEIR lane, not every project
   * at once. Same nonce/acknowledge contract as `projectBoardRequest`.
   */
  const {
    request: boardAssigneeRequest,
    setRequest: setBoardAssigneeRequest,
    requestOnce: requestBoardAssignee,
  } = useOneShotSurfaceRequest<{ bot: string }>();
  const openBoardAssignee = (bot: string) =>
    openOneShotSurface(requestBoardAssignee, { bot }, "kanban", { assignee: bot });
  /**
   * One-shot request to open ONE message room in the Messages view.
   *
   * A project's room is named by the crew service, not by the client, so the
   * caller passes the name the server gave. Same nonce/acknowledge contract as
   * the two requests above.
   */
  const {
    request: roomOpenRequest,
    setRequest: setRoomOpenRequest,
    requestOnce: requestRoomOpen,
  } = useOneShotSurfaceRequest<{ name: string }>();
  const openRoomDetail = (name: string) =>
    openOneShotSurface(requestRoomOpen, { name }, "messages", { room: name });
  /** One-shot request to open ONE company in the Companies view. */
  const {
    request: companyOpenRequest,
    setRequest: setCompanyOpenRequest,
    requestOnce: requestCompanyOpen,
  } = useOneShotSurfaceRequest<{ companyId: string; panel?: CompanyOpenPanel }>();
  const openCompany = (companyId: string, panel?: CompanyOpenPanel) =>
    openOneShotSurface(
      requestCompanyOpen,
      { companyId, ...(panel !== undefined ? { panel } : {}) },
      "company",
      { company: companyId, ...(panel ? { panel } : {}) },
    );
  const openEmployeeBot = (handle: string) => {
    const bot = bots.find((candidate) => candidate.name.toLowerCase() === handle.toLowerCase());
    if (!bot) {
      setNotice(`Bot profile ${handle} is not present in the roster`);
      return;
    }
    setBotsTab("profiles");
    setInspectedBot(bot);
    setView("bots");
  };
  return {
    projectDetailRequest,
    setProjectDetailRequest,
    openProjectDetails,
    projectBoardRequest,
    setProjectBoardRequest,
    openProjectBoard,
    boardAssigneeRequest,
    setBoardAssigneeRequest,
    openBoardAssignee,
    roomOpenRequest,
    setRoomOpenRequest,
    openRoomDetail,
    companyOpenRequest,
    setCompanyOpenRequest,
    openCompany,
    openEmployeeBot,
  };
}
