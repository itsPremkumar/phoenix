"use client";

// The Details tab: the room's identity and metadata as labelled rows, the full
// group charter, the recent org/delivery events, and the destructive exits.
//
// Moved out of the old details pane. The metadata read is the shared group
// tree read, so its failure is named here with a Retry instead of rendering
// "not reported" as if nothing existed. A bound project or company is a real
// link (or the section's own open handler), never a name-shaped string.

import { useState, type ReactNode } from "react";
import { text } from "@/lib/api-envelope";
import { deleteRoom } from "@/lib/comm";
import { errMsg } from "@/lib/http";
import { companyViewUrl, projectViewUrl } from "@/lib/workspace-view";
import { GroupProfilePanel } from "@/components/groups/GroupProfilePanel";
import { ConfirmDialog } from "@/components/primitives/overlays/ConfirmDialog";
import {
  Btn,
  DetailRow,
  EmptyState,
  ErrorBox,
  SkeletonList,
} from "@/components/ui";
import { Avatar } from "./Avatar";
import { railReadState } from "./context-rail";
import type { MessagesModel } from "./useMessagesWorkspace";

export function DetailsPane(props: {
  model: MessagesModel;
  /** Profile pictures, keyed by agent name, for the member summary. */
  avatars: Record<string, string> | undefined;
  /** Open the project this room is bound to, from the group's own profile. */
  onOpenProjectDetails?: ((projectId: string) => void) | undefined;
}) {
  const {
    activeMembers,
    activeRoster,
    events,
    eventsError,
    groupCompanies,
    groupProjects,
    load,
    loading,
    openRoom,
    sel,
    setError,
    setSel,
    tree,
    treeError,
  } = props.model;
  const [confirmDeleteRoom, setConfirmDeleteRoom] = useState(false);
  const [confirmLeave, setConfirmLeave] = useState(false);

  if (!sel) return null;
  const isGroup = sel.kind === "group";
  const roomNode = isGroup
    ? (tree.find((node) => node.name === sel.name) ?? null)
    : null;
  const roomId =
    roomNode?.room_id ?? activeRoster?.room_id ?? (isGroup ? sel.name : sel.peer);
  const kindLabel = isGroup ? "Group room" : "Direct thread";

  const metadataState = railReadState({
    error: treeError,
    loading: loading && tree.length === 0,
    count: roomNode ? 1 : 0,
  });

  const eventsState = railReadState({
    error: eventsError,
    loading,
    count: events.length,
  });

  const project = roomNode?.project_id
    ? (groupProjects.find((p) => p.id === roomNode.project_id) ?? null)
    : null;
  const company = project?.company_id
    ? (groupCompanies.find((c) => c.company_id === project.company_id) ?? null)
    : null;

  const created = roomNode?.created_at ? new Date(roomNode.created_at) : null;
  const createdLabel =
    created && !Number.isNaN(created.getTime()) ? created.toLocaleString() : null;

  // A binding is a link, not a name-shaped string: the project opens through
  // the section handler when it has one (so the hub can take over), otherwise
  // through the workspace's own deep link; the company always has a view URL.
  const projectValue = project ? (
    props.onOpenProjectDetails ? (
      <button
        type="button"
        onClick={() => props.onOpenProjectDetails?.(project.id)}
        className="font-semibold text-primary hover:underline"
        title={`Open project ${project.name}`}
      >
        {project.name}
      </button>
    ) : (
      <a
        href={projectViewUrl(project.id)}
        className="font-semibold text-primary hover:underline"
      >
        {project.name}
      </a>
    )
  ) : (
    (roomNode?.project_id ?? null)
  );
  const companyValue = company ? (
    <a
      href={companyViewUrl(company.company_id)}
      className="font-semibold text-primary hover:underline"
    >
      {company.name}
    </a>
  ) : (
    (project?.company_id ?? null)
  );

  // One metadata row per field the group tree actually answered, and one
  // sentence naming the rest: four rows each reading "not reported" is the
  // same absence repeated, not four facts.
  const metadataFields: Array<{ label: string; value: ReactNode }> = [
    { label: "Created", value: createdLabel },
    { label: "Lifecycle", value: roomNode?.scope.state ?? null },
    { label: "Project", value: projectValue },
    { label: "Company", value: companyValue },
  ];
  const missingMetadata = metadataFields
    .filter((field) => !field.value)
    .map((field) => field.label.toLowerCase());

  const onDeleteRoom = async () => {
    if (!isGroup) return;
    try {
      await deleteRoom(sel.name);
      setSel(null);
      void load();
    } catch (e) {
      setError(errMsg(e));
    }
  };

  return (
    <div className="space-y-3">
      <section className="rounded-xl border border-border/60 bg-card/50 p-3 space-y-1">
        <p className="text-xs font-bold">Room details</p>
        <DetailRow
          label="Room"
          value={sel.kind === "group" ? `# ${sel.name}` : sel.peer}
        />
        <DetailRow label="Room id" value={roomId} mono />
        <DetailRow label="Kind" value={kindLabel} />
        <DetailRow
          label="Members"
          value={
            <span className="inline-flex items-center gap-1.5">
              <span className="inline-flex -space-x-1.5" aria-hidden="true">
                {activeMembers.slice(0, 4).map((name) => (
                  <Avatar
                    key={name}
                    name={name}
                    avatar={props.avatars?.[name] ?? null}
                    size="sm"
                  />
                ))}
              </span>
              {activeMembers.length}
            </span>
          }
        />
      </section>

      {isGroup && (
        <section className="rounded-xl border border-border/60 bg-card/50 p-3 space-y-1">
          <p className="text-xs font-bold">Room metadata</p>
          {metadataState === "error" ? (
            <ErrorBox
              message={`Room metadata could not be read — not empty. (${treeError ?? ""})`}
              onRetry={() => void load()}
            />
          ) : metadataState === "loading" ? (
            <SkeletonList rows={2} />
          ) : metadataState === "empty" ? (
            <EmptyState
              title="Room metadata not reported"
              hint="The group tree has no node for this room, so its creation date and scope are unknown rather than empty."
            />
          ) : (
            <>
              {metadataFields.map((field) =>
                field.value ? (
                  <DetailRow
                    key={field.label}
                    label={field.label}
                    value={field.value}
                  />
                ) : null,
              )}
              {missingMetadata.length > 0 && (
                <p className="text-xs text-muted-foreground">
                  Not reported by the group tree: {missingMetadata.join(", ")}.
                </p>
              )}
            </>
          )}
        </section>
      )}

      {isGroup && (
        <GroupProfilePanel
          roomName={sel.name}
          onError={setError}
          onChanged={() => {
            void load();
          }}
          onCloned={(name) => void openRoom(name)}
          onOpenProjectDetails={props.onOpenProjectDetails}
        />
      )}

      <section className="rounded-xl border border-border/60 bg-card/50 p-3 space-y-2">
        <p className="text-xs font-bold">Recent team events</p>
        {eventsState === "error" ? (
          <ErrorBox
            message={`Team events unavailable — failed to load, not empty. (${eventsError ?? ""})`}
            onRetry={() => void load()}
          />
        ) : eventsState === "loading" ? (
          <SkeletonList rows={2} />
        ) : eventsState === "empty" ? (
          <EmptyState
            title="No team events yet"
            hint="The org event feed reported nothing for this workspace — an empty feed, not a failed read."
          />
        ) : (
          <ul className="space-y-1">
            {events.slice(0, 6).map((e) => {
              const eventType = text(e["event_type"] ?? e["type"], "event");
              // A delivery/org event without a stamp is said as such - an
              // empty time would read as "just now".
              const stamp = text(e["at"] ?? e["created_at"] ?? e["timestamp"]);
              const summary = text(
                e["summary"] ?? e["description"],
                "no summary was reported",
              ).slice(0, 100);
              return (
                <li
                  key={text(
                    e["event_id"] ?? e["id"],
                    `${eventType}-${stamp || text(e["summary"])}`,
                  )}
                  data-org-event
                  className="rounded-lg bg-muted/40 px-2 py-1.5"
                >
                  <div className="flex items-baseline justify-between gap-2">
                    <p className="min-w-0 truncate text-xs font-semibold">
                      {eventType}
                    </p>
                    <span className="shrink-0 text-xs text-muted-foreground">
                      {stamp || "time not reported"}
                    </span>
                  </div>
                  <p className="text-xs text-muted-foreground">{summary}</p>
                </li>
              );
            })}
          </ul>
        )}
      </section>

      <section className="rounded-xl border border-border/60 bg-card/50 p-3 space-y-2">
        <p className="text-xs font-bold">Room actions</p>
        {isGroup && (
          <Btn variant="danger" onClick={() => setConfirmDeleteRoom(true)}>
            Delete group
          </Btn>
        )}
        <Btn variant="danger" onClick={() => setConfirmLeave(true)}>
          Close conversation
        </Btn>
        <p className="text-xs text-muted-foreground">
          Closing hides the conversation here. The group and its history stay on
          the server; open it again from the list.
        </p>
        <ConfirmDialog
          open={confirmDeleteRoom}
          onCancel={() => setConfirmDeleteRoom(false)}
          onConfirm={async () => {
            await onDeleteRoom();
            setConfirmDeleteRoom(false);
          }}
          title="Delete this group?"
          description={`"${isGroup ? sel.name : ""}" and its history are removed. This cannot be undone.`}
          confirmLabel="Delete group"
          destructive
        />
        <ConfirmDialog
          open={confirmLeave}
          onCancel={() => setConfirmLeave(false)}
          onConfirm={() => {
            setConfirmLeave(false);
            setSel(null);
          }}
          title="Close this conversation?"
          description="The conversation closes here. Nothing is deleted, and the room keeps its members and history."
          confirmLabel="Close conversation"
        />
      </section>
    </div>
  );
}
