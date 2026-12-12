"use client";

// The conversation column: search, the scope and filter chip rows, the GROUPS
// lenses and every row, filed into attention-ordered sections.

import { useState } from "react";
import type { ReactNode } from "react";
import {
  ChevronDown,
  AtSign,
  FolderPlus,
  Plus,
  Search,
  UserPlus,
  X,
} from "lucide-react";
import { GroupTreeSidebar, NewSubgroupForm } from "@/components/sections/GroupTreeSidebar";
import { Btn, EmptyState, ErrorBox, Field, SkeletonList, inputCls } from "@/components/ui";
import { createGroup as createCompanyGroup } from "@/lib/company";
import { createRoom, createRoomFromTemplate, moveGroup } from "@/lib/comm";
import { groupAvatarEmoji, GROUP_AVATAR_GENERATED_TITLE } from "@/lib/group-avatar";
import { visibleTreeNodes } from "@/lib/groups-tree";
import { inboxCopyVisible } from "./layout";
import { errMsg } from "@/lib/http";
import { hiddenSummary, sectionConversations, unreadLabel } from "@/lib/messages-view";
import { Avatar } from "./Avatar";
import { FOCUS_RING } from "./shared";
import { resolveIdentity } from "./identity";
import { presenceDotClass, resolvePresence } from "./roster";
import {
  ATTENTION_LABELS,
  INBOX_FILTER_LABELS,
  SCOPE_LABELS,
  inboxEmptyState,
  orderedSections,
  resolveUnread,
  sectionBodyId,
  sectionHeadingId,
  sectionIsOpen,
  withoutGroupRows,
  type AttentionKind,
} from "./inbox";
import type { Conv, Filter, GroupsTab } from "./types";
import type { MessagesModel } from "./useMessagesWorkspace";

/**
 * The chip labels, one place, because the key is not always the word.
 *
 * `direct` is labelled **A2A** and `a2u` **A→U**: the pair names the two
 * directions of the same mailbox. **A2A** is every direct thread — agent to
 * agent and agent to you alike, which is what the workspace's own vocabulary
 * calls that list. **A→U** narrows it to the threads carrying mail an agent
 * addressed *to you by name*. The keys stay `direct`/`a2u` — they are the
 * wire/state vocabulary, not copy.
 */
const FILTER_LABELS: Record<Filter, string> = {
  all: "All",
  unread: "Unread",
  groups: "Groups",
  direct: "A2A",
  a2u: "A→U",
  decisions: "Decisions",
  blockers: "Blockers",
  "needs-you": "Needs you",
};

/**
 * The dot a row's attention kind wears.
 *
 * Semantic status tokens only - the same ones the agents' own status dots use -
 * so the inbox reads in the workspace's colour language rather than a private
 * palette. The label travels with the dot as hidden text, so the row's
 * accessible name says why it is marked.
 */
const ATTENTION_DOTS: Record<AttentionKind, string> = {
  approval: "bg-agent-status-attention",
  input: "bg-agent-status-attention",
  failure: "bg-agent-status-error",
  running: "bg-agent-status-online",
  unread: "bg-primary",
};

/**
 * One chip's shape: a 44px touch target on coarse pointers, a visible focus
 * ring, and motion that yields to the reduced-motion preference.
 */
const CHIP_CLASS = `shrink-0 text-xs px-2.5 py-1 rounded-full font-semibold inline-flex items-center gap-1 motion-safe:transition-colors motion-reduce:transition-none dur-fast ${FOCUS_RING} [@media(pointer:coarse)]:min-h-11`;

/** One conversation row - the same shape in every lens. */
const ROW_CLASS =
  "relative w-full flex items-center gap-3 px-3 py-2.5 text-left border-b border-border/40 motion-safe:transition-colors motion-reduce:transition-none dur-fast focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-primary/60 [@media(pointer:coarse)]:min-h-11";

/** One GROUPS lens tab. */
const GROUP_TAB_CLASS = `text-xs font-bold uppercase tracking-wider px-2 py-1 rounded-md motion-safe:transition-colors motion-reduce:transition-none dur-fast ${FOCUS_RING} [@media(pointer:coarse)]:min-h-11`;

/** The GROUPS tablist's one panel (the lens and the sections below it). */
const GROUP_VIEWS_PANEL_ID = "messages-groups-panel";
const groupTabId = (key: GroupsTab) => `messages-groups-tab-${key}`;

export function ConversationList({
  model,
  inSheet = false,
}: {
  model: MessagesModel;
  /** This copy is the one inside the legacy inbox sheet. */
  inSheet?: boolean;
}) {
  const {
    activeConvId,
    allConvs,
    attentionByConv,
    avatarByName,
    busyByRoom,
    chipCounts,
    collapsed,
    convListRef,
    convs,
    createTemplate,
    creatingRoom,
    dms,
    dmsError,
    error,
    events,
    exitSearch,
    filter,
    fmtTime,
    groupBusyCount,
    groupCompanies,
    groupCompaniesNote,
    groupProjects,
    groupProjectsNote,
    groupsTab,
    inboxBuckets,
    inboxFilter,
    inboxFilterCounts,
    listIsSheet,
    listSheetOpen,
    live,
    load,
    loading,
    membersByRoom,
    membersError,
    newDm,
    newGroup,
    newGroupCompany,
    newGroupParent,
    newGroupProject,
    onConvKeyDown,
    onCreateSubgroup,
    onSearchKeyDown,
    openConversation,
    openRoom,
    props,
    roomMsgs,
    rooms,
    roomsError,
    roster,
    rosterError,
    scope,
    scopeCounts,
    scopedConvs,
    search,
    sel,
    send,
    setCollapsed,
    setCreateTemplate,
    setCreatingRoom,
    setError,
    setFilter,
    setGroupsTab,
    setInboxFilter,
    setListSheetOpen,
    setMergingRoom,
    setNewDm,
    setNewGroup,
    setNewGroupCompany,
    setNewGroupParent,
    setNewGroupProject,
    setScope,
    setSearch,
    setShowNewGroup,
    setSubgroupFor,
    showNewGroup,
    startDm,
    subgroupFor,
    templates,
    tree,
    treeError,
    unreadByRoom,
  } = model;

  /**
   * The column's own UI state: which sections are folded and whether the
   * legacy filter chips are disclosed. Neither is workspace state - folding a
   * section changes nothing about what was read.
   */
  const [folded, setFolded] = useState<Record<string, boolean>>({});
  const [moreFilters, setMoreFilters] = useState(false);

  // In the legacy list-sheet layout the inbox lives in the left sheet while
  // it is open. The MasterDetail copy behind it yields so the list is not
  // mounted twice; the sheet's own copy (`inSheet`) is the visible one.
  if (!inboxCopyVisible({ inSheet, listIsSheet, listSheetOpen })) return null;

  // The kind partition is the shared one (`sectionConversations`), never a
  // second `c.kind === "group"` beside it. `convs` drives the controls and the
  // scoped rows drive the tree lens, so a scope that hides groups also hides
  // their tree.
  const kindSections = sectionConversations(
    convs,
    filter === "a2u" ? FILTER_LABELS.a2u : FILTER_LABELS.direct,
  );
  const scopedKindSections = sectionConversations(
    scopedConvs,
    filter === "a2u" ? FILTER_LABELS.a2u : FILTER_LABELS.direct,
  );
  // Every GROUPS lens reads the scoped rows: with scope=Direct the Working
  // tab must not list groups the scope hid.
  const scopedGroupRows =
    scopedKindSections.find((section) => section.key === "groups")?.rows ?? [];
  /**
   * What the GROUPS tree shows.
   *
   * Narrowed to exactly the visible rooms or the tree's branches would
   * disagree with the list's count. A room the flat read never reported stays
   * (two reads disagreeing must not delete a branch), and a matching child is
   * promoted to root when the filter hid its parent.
   */
  const groupVisibleTree = visibleTreeNodes(
    tree,
    new Set(scopedGroupRows.map((row) => row.title.slice(2))),
    new Set(rooms.map((room) => room.name)),
  );

  /**
   * Group creation, rendered as the list rows it sits among.
   *
   * Both controls wear the same row shape as the rooms below — creation is a
   * listing action, not a header toolbar — and the first one wears the group
   * icon every group row wears. The two call sites are the Groups section
   * itself and the "No chats yet" empty state (reachable exactly when no
   * conversation, and so no Groups section, exists), so the controls are
   * never offered in two places at once.
   */
  const renderGroupControls = () => (
    <div>
      <button
        type="button"
        onClick={() => setShowNewGroup((v) => !v)}
        aria-expanded={showNewGroup}
        className="w-full flex items-center gap-3 px-3 py-2.5 text-left border-b border-border/40 motion-safe:transition-colors motion-reduce:transition-none dur-fast hover:bg-muted/40 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-primary/60 [@media(pointer:coarse)]:min-h-11"
      >
        {/* The same group glyph every group row wears — creation is a row of
            this list, not a toolbar button parked above it. */}
        <Avatar name="__new_group__" group size="lg">
          <span
            className="absolute -right-0.5 -bottom-0.5 size-3.5 rounded-full bg-primary text-primary-foreground ring-2 ring-background inline-flex items-center justify-center"
            aria-hidden="true"
          >
            <Plus className="size-2.5" />
          </span>
        </Avatar>
        <span className="flex-1 text-xs font-semibold">New group</span>
      </button>
      {/* Nested groups: nest one inside the open group, at any time. */}
      <button
        type="button"
        onClick={() => setSubgroupFor(sel?.kind === "group" ? sel.name : null)}
        disabled={!sel || sel.kind !== "group"}
        title={
          sel?.kind === "group"
            ? `Add a group inside ${sel.name}`
            : "Open a group first"
        }
        className="w-full flex items-center gap-3 px-3 py-2.5 text-left border-b border-border/40 motion-safe:transition-colors motion-reduce:transition-none dur-fast hover:bg-muted/40 disabled:opacity-50 disabled:hover:bg-transparent focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-primary/60 [@media(pointer:coarse)]:min-h-11"
      >
        <span className="size-10 shrink-0 rounded-full bg-muted text-muted-foreground inline-flex items-center justify-center">
          <FolderPlus className="size-4" aria-hidden="true" />
        </span>
        <span className="flex-1 text-xs font-semibold">
          Add group inside
          {sel?.kind === "group" && (
            <span className="ml-1.5 text-xs font-normal text-muted-foreground">
              — {sel.name}
            </span>
          )}
        </span>
      </button>
      {subgroupFor && (
        <div className="px-3 py-2">
          <NewSubgroupForm
            parentName={subgroupFor}
            onCreate={(body) => onCreateSubgroup(subgroupFor, body)}
            onCancel={() => setSubgroupFor(null)}
          />
        </div>
      )}
      {showNewGroup && (
        <div className="px-3 py-2">
          <div className="rounded-xl border border-border/60 p-2.5 space-y-2 bg-card">
            <Field label="Start from a template" hint="Ops rooms are broadcast: the operator posts, the agents act.">
              <select
                value={createTemplate}
                onChange={(e) => setCreateTemplate(e.target.value)}
                className={inputCls}
              >
                <option value="none">Plain group</option>
                {templates.map((template) => (
                  <option key={template.key} value={template.key}>
                    {template.name}
                  </option>
                ))}
              </select>
            </Field>
            <Field
              label="Company"
              hint={
                groupCompaniesNote
                  ? `Company list unavailable: ${groupCompaniesNote}`
                  : newGroupProject
                    ? "A selected project owns the group's scope; the core group store does not attach a company."
                    : newGroupCompany
                      ? "Company groups accept active employees of that company as members."
                      : "Optional. Leave empty for an unscoped group."
              }
            >
              <select
                value={newGroupCompany}
                onChange={(e) => setNewGroupCompany(e.target.value)}
                className={inputCls}
                aria-label="Company for new group"
              >
                <option value="">No company (unscoped)</option>
                {groupCompanies.map((company) => (
                  <option key={company.company_id} value={company.company_id}>
                    {company.name || company.company_id} · {company.company_id}
                  </option>
                ))}
              </select>
            </Field>
            <Field
              label="Project"
              hint={
                groupProjectsNote
                  ? `Project list unavailable: ${groupProjectsNote}`
                  : "Optional. A project-scoped group is created in the core group store."
              }
            >
              <select
                value={newGroupProject}
                onChange={(e) => setNewGroupProject(e.target.value)}
                className={inputCls}
                aria-label="Project for new group"
              >
                <option value="">No project (unscoped)</option>
                {groupProjects.map((project) => (
                  <option key={project.id} value={project.id}>
                    {project.name} · {project.id}
                  </option>
                ))}
              </select>
            </Field>
            <Field
              label="Inside group"
              hint="Optional. Nest this group under an existing one."
            >
              <select
                value={newGroupParent}
                onChange={(e) => setNewGroupParent(e.target.value)}
                className={inputCls}
                aria-label="Parent group for new group"
              >
                <option value="">Top level (no parent)</option>
                {rooms.map((room) => (
                  <option key={room.name} value={room.name}>
                    {room.name}
                  </option>
                ))}
              </select>
            </Field>
            <Field label="Group name">
              <input
                value={newGroup.name}
                onChange={(e) =>
                  setNewGroup({ ...newGroup, name: e.target.value })
                }
                placeholder="project-atlas"
                className={`${inputCls} font-mono`}
              />
            </Field>
            <Field label="Members (comma-separated bot names)">
              <input
                value={newGroup.members}
                onChange={(e) =>
                  setNewGroup({ ...newGroup, members: e.target.value })
                }
                placeholder="architect, backend, qa"
                className={inputCls}
              />
            </Field>
            <Btn
              onClick={() => {
                if (!newGroup.name.trim() || creatingRoom) return;
                setCreatingRoom(true);
                const name = newGroup.name.trim();
                const parent = newGroupParent.trim();
                const members = newGroup.members
                  .split(",")
                  .map((m) => m.trim())
                  .filter(Boolean);
                const done = () => {
                  setNewGroup({ name: "", members: "" });
                  setNewGroupCompany("");
                  setNewGroupProject("");
                  setNewGroupParent("");
                  setCreateTemplate("none");
                  setShowNewGroup(false);
                  load();
                };
                // Nesting is a separate step so every creation path supports it,
                // including company-scoped groups and template-provisioned rooms.
                const nest = async (createdName: string) => {
                  if (!parent) return;
                  try {
                    await moveGroup(createdName, parent);
                  } catch (e) {
                    setError(`The group was created but could not be nested: ${errMsg(e)}`);
                  }
                };
                const create = async () => {
                  // A project scope goes to the core group store, which is the
                  // only create path that accepts project_id. It takes
                  // precedence over company scope (the company endpoint has
                  // no project field); the hint says so in the form.
                  if (newGroupProject) {
                    if (createTemplate !== "none") {
                      await createRoomFromTemplate({
                        template: createTemplate,
                        name,
                        ...(members.length ? { members } : {}),
                        project_id: newGroupProject,
                      });
                    } else {
                      await createRoom(name, members, { project_id: newGroupProject });
                    }
                    await nest(name);
                  } else if (newGroupCompany) {
                    const result = await createCompanyGroup(newGroupCompany, { name, members });
                    const row = result?.result as Record<string, unknown> | undefined;
                    const created = typeof row?.name === "string" && row.name ? row.name : name;
                    await nest(created);
                  } else if (createTemplate !== "none") {
                    await createRoomFromTemplate({
                      template: createTemplate,
                      name,
                      ...(members.length ? { members } : {}),
                    });
                    await nest(name);
                  } else {
                    await createRoom(name, members);
                    await nest(name);
                  }
                };
                create()
                  .then(done)
                  .catch((e) => setError(errMsg(e)))
                  .finally(() => setCreatingRoom(false));
              }}
              disabled={!newGroup.name.trim() || creatingRoom}
            >
              Create group
            </Btn>
          </div>
        </div>
      )}
    </div>
  );

  /** The lenses over the GROUPS section; exactly one renders at a time. */
  const groupTabs = [
    { key: "all", label: "All" },
    { key: "tree", label: "Tree" },
    { key: "working", label: "Working now" },
  ] as const;

  const renderGroupTabs = () => (
    <div
      className="flex gap-1 px-3 pt-2 pb-1"
      role="tablist"
      aria-label="Group views"
    >
      {groupTabs.map((t) => (
        <button
          key={t.key}
          type="button"
          role="tab"
          id={groupTabId(t.key)}
          aria-controls={GROUP_VIEWS_PANEL_ID}
          aria-selected={groupsTab === t.key}
          onClick={() => setGroupsTab(t.key)}
          className={`${GROUP_TAB_CLASS} ${
            groupsTab === t.key
              ? "bg-primary text-primary-foreground"
              : "text-muted-foreground hover:text-foreground hover:bg-muted/60"
          }`}
        >
          {t.label}
        </button>
      ))}
    </div>
  );

  /**
   * The "Working now" lens: rooms whose measured roster has a working member.
   *
   * A room whose presence was never read is NOT quietly "not working" — that
   * would dress an unread roster up as a quiet one. It stays out of the list
   * and is named in the notice above it, or becomes the empty state itself
   * when every room is unread.
   */
  const renderWorkingTab = (rows: Conv[]) => {
    const working = rows.filter((c) => groupBusyCount(c.id) > 0);
    const unread = rows.filter(
      (c) =>
        c.kind === "group" &&
        (membersByRoom[c.title.slice(2)] === undefined ||
          !!membersError[c.title.slice(2)]),
    );
    if (working.length === 0) {
      return (
        <div className="p-3">
          <EmptyState
            title={
              unread.length === 0
                ? "No bots are working right now"
                : "Nothing shown as working"
            }
            hint={
              unread.length === 0
                ? "Every group roster was read, and none report a working member. This is live presence, not an error."
                : `Presence was not read for ${unread.length} group${unread.length === 1 ? "" : "s"} — a member could be working in one, but nothing unmeasured is shown as working.`
            }
          />
        </div>
      );
    }
    return (
      <>
        {unread.length > 0 && (
          <p className="px-3 py-1.5 text-xs text-agent-status-attention">
            {unread.length} group{unread.length === 1 ? "" : "s"} not shown —
            presence was not read for {unread.length === 1 ? "it" : "them"}.
          </p>
        )}
        {working.map(renderConvRow)}
      </>
    );
  };

  /**
   * One flat conversation row.
   *
   * Direct threads always render through this. Group rooms render through it
   * as the GROUPS section's default list — each row carrying its members'
   * live presence — through the "Working now" lens, and as the fallback while
   * the tree read is unavailable; never beside the tree, so a room is still
   * listed only once at a time.
   */
  const renderConvRow = (c: Conv) => {
    const isActive = activeConvId !== null && c.id === activeConvId;
    // The one attention model, read - never re-derived for the row.
    const attention = attentionByConv[c.id] ?? null;
    // The one unread fact: a count nobody measured stays unreported, and the
    // row's weight, pill and accessible name all read this answer.
    const unread = resolveUnread({
      count: c.unread,
      reported: c.unreadReported !== false,
    });
    return (
      <button
        key={c.id}
        type="button"
        data-conv-row
        onClick={() => openConversation(c)}
        aria-current={isActive ? "true" : undefined}
        className={`${ROW_CLASS} ${isActive ? "bg-primary/[0.07]" : "hover:bg-muted/40"}`}
      >
        {isActive && (
          <span
            className="absolute left-0 top-1.5 bottom-1.5 w-0.5 rounded-full bg-primary"
            aria-hidden="true"
          />
        )}
        <Avatar
          name={c.title}
          avatar={
            c.kind === "group" ? groupAvatarEmoji(c.title.slice(2)) : null
          }
          title={c.kind === "group" ? GROUP_AVATAR_GENERATED_TITLE : undefined}
          group={c.kind === "group"}
          size="lg"
        >
          {/* A group row shows how many of its members are actually
              working. Counted from the measured roster, and only
              once the roster was read — an unread roster shows no
              dot rather than a green one. */}
          {c.kind === "group" && groupBusyCount(c.id) > 0 && (
            <span
              className="absolute -right-0.5 -bottom-0.5 size-2.5 rounded-full bg-agent-status-online ring-2 ring-background"
              title={`${groupBusyCount(c.id)} member${groupBusyCount(c.id) === 1 ? "" : "s"} working now`}
              aria-label={`${groupBusyCount(c.id)} members working now`}
            />
          )}
        </Avatar>
        <span className="flex-1 min-w-0">
          <span className="flex items-center gap-1.5">
            <span
              className={`text-xs truncate flex-1 ${unread.hasUnread ? "font-bold" : "font-semibold"}`}
            >
              {c.title}
            </span>
            {attention && (
              <span
                data-attention={attention}
                className="inline-flex shrink-0 items-center gap-1"
              >
                <span
                  className={`size-1.5 rounded-full ${ATTENTION_DOTS[attention]}`}
                  aria-hidden="true"
                />
                <span className="sr-only">{ATTENTION_LABELS[attention]}</span>
              </span>
            )}
            <span
              className={`text-xs shrink-0 tabular-nums ${unread.hasUnread ? "text-primary font-semibold" : "text-muted-foreground"}`}
            >
              {fmtTime(c.lastAt)}
            </span>
          </span>
          <span className="flex items-center gap-1.5 mt-0.5">
            <span
              className={`text-xs truncate flex-1 ${unread.hasUnread ? "text-foreground/90" : "text-muted-foreground"}`}
            >
              {c.subtitle} — {c.lastText || "…"}
            </span>
            {unread.count === null ? (
              // Not measured is not zero: an unread room history says so
              // instead of claiming the room has been read.
              <span
                className="text-xs font-semibold text-muted-foreground rounded-full border border-border/70 min-w-5 h-5 inline-flex items-center justify-center px-1 shrink-0"
                title={unread.label}
                aria-label={`${unread.label} in ${c.title}`}
              >
                {unread.pillLabel}
              </span>
            ) : unread.hasUnread ? (
              <span
                className="text-xs font-bold bg-primary text-primary-foreground rounded-full min-w-5 h-5 inline-flex items-center justify-center px-1 shrink-0 tabular-nums"
                aria-label={`${unread.label} in ${c.title}`}
              >
                {unreadLabel(c.unread)}
              </span>
            ) : null}
          </span>
          {/* The bots themselves, with their measured presence — the row is a
              claim about who is in the room, so the roster behind it is read
              for every group (see the presence effect) and a dot only appears
              once that read answered. An unread roster shows neutral dots and
              says so on hover, never a green one nobody measured. */}
          {c.kind === "group" && c.members.length > 0 && (
            <span className="flex items-center gap-1 mt-1">
              {c.members.slice(0, 4).map((m) => {
                const list = membersByRoom[c.title.slice(2)];
                const read =
                  list !== undefined && !membersError[c.title.slice(2)];
                const entry = list?.find((x) => x.name === m);
                // The same identity and presence answer the header and the
                // rail render for this agent.
                const identity = resolveIdentity({
                  name: m,
                  displayName: entry?.displayName,
                  avatar: avatarByName[m] ?? null,
                });
                const presence = resolvePresence(entry?.state ?? null);
                return (
                  <span
                    key={m}
                    className="relative"
                    title={
                      read
                        ? `${identity.displayName} — ${entry?.state ? presence.label : "state not reported"}`
                        : `${identity.displayName} — presence not read`
                    }
                  >
                    <Avatar
                      name={identity.key}
                      avatar={identity.avatar}
                      size="sm"
                    />
                    <span
                      className={`absolute -right-0.5 -bottom-0.5 size-2 rounded-full ring-1 ring-background ${
                        read
                          ? presenceDotClass(entry?.state ?? null)
                          : "bg-muted-foreground/30"
                      }`}
                      aria-hidden="true"
                    />
                  </span>
                );
              })}
              {c.members.length > 4 && (
                <span className="text-xs text-muted-foreground pl-0.5">
                  +{c.members.length - 4}
                </span>
              )}
            </span>
          )}
        </span>
      </button>
    );
  };

  return (
            <nav
              aria-label="Rooms and threads"
              className="flex min-h-0 flex-1 flex-col bg-agent-surface-panel/40"
            >
              <div className="p-3 space-y-2 border-b border-border/60">
                <div className="relative">
              <Search className="size-3.5 absolute left-2.5 top-1/2 -translate-y-1/2 text-muted-foreground" />
              <input
                value={search}
                onChange={(e) => setSearch(e.target.value)}
                onKeyDown={onSearchKeyDown}
                placeholder="Search chats…"
                aria-label="Search chats"
                className={`${inputCls} pl-8 ${search ? "pr-8" : ""}`}
              />
              {search && (
                <button
                  type="button"
                  onClick={exitSearch}
                  className="absolute right-2 top-1/2 -translate-y-1/2 p-0.5 rounded hover:bg-muted text-muted-foreground"
                  title="Clear search"
                  aria-label="Clear search"
                >
                  <X className="size-3.5" aria-hidden="true" />
                </button>
              )}
            </div>
            {/* One chip row: four presets over the existing scope+lens
                state (All / Unread / Groups / Direct), each counting what
                it would show under the current search. Everything else —
                Needs you, A→U, Decisions, Blockers and the project/company
                scopes — lives behind More, still measured by the same
                predicates the list renders with. A chip that reads `0` is
                the useful answer: nothing to see. */}
            <div
              className="flex gap-1 overflow-x-auto flex-nowrap -mx-0.5 px-0.5 pb-0.5"
              role="group"
              aria-label="Conversations filter"
            >
              {(
                [
                  {
                    key: "all",
                    label: "All",
                    count: scopeCounts.all,
                    active: scope === "all" && inboxFilter === "all",
                    onClick: () => {
                      setScope("all");
                      setInboxFilter("all");
                    },
                  },
                  {
                    key: "unread",
                    label: "Unread",
                    count: inboxFilterCounts.unread,
                    active: inboxFilter === "unread",
                    onClick: () => {
                      setScope("all");
                      setInboxFilter("unread");
                    },
                  },
                  {
                    key: "groups",
                    label: "Groups",
                    count: scopeCounts.groups,
                    active: scope === "groups" && inboxFilter === "all",
                    onClick: () => {
                      setScope("groups");
                      setInboxFilter("all");
                    },
                  },
                  {
                    key: "direct",
                    label: "Direct",
                    count: inboxFilterCounts.a2a,
                    active: inboxFilter === "a2a",
                    onClick: () => {
                      setScope("direct");
                      setInboxFilter("a2a");
                    },
                  },
                ]
              ).map((chip) => (
                <button
                  key={chip.key}
                  type="button"
                  onClick={chip.onClick}
                  aria-pressed={chip.active}
                  className={`${CHIP_CLASS} ${
                    chip.active
                      ? "bg-primary text-primary-foreground elev-1"
                      : chip.count === 0
                        ? "bg-muted/40 text-muted-foreground/70 hover:text-foreground hover:bg-muted/60"
                        : "bg-muted/60 text-muted-foreground hover:text-foreground hover:bg-muted"
                  }`}
                >
                  {chip.label}
                  <span
                    className={`text-xs font-bold tabular-nums ${chip.active ? "text-primary-foreground/80" : "text-muted-foreground/80"}`}
                  >
                    {chip.count}
                  </span>
                </button>
              ))}
              <button
                type="button"
                onClick={() => setMoreFilters((value) => !value)}
                aria-expanded={moreFilters}
                aria-controls="messages-more-filters"
                aria-pressed={
                  inboxFilter === "needs-you" ||
                  inboxFilter === "a2u" ||
                  filter === "decisions" ||
                  filter === "blockers" ||
                  scope === "projects" ||
                  scope === "companies" ||
                  scope === "archived"
                }
                className={`${CHIP_CLASS} text-muted-foreground hover:text-foreground hover:bg-muted/60`}
              >
                More
              </button>
            </div>
            {moreFilters && (
              <div
                id="messages-more-filters"
                className="flex gap-1 overflow-x-auto flex-nowrap -mx-0.5 px-0.5 pb-0.5"
                role="group"
                aria-label="More filters"
              >
                {(
                  [
                    {
                      key: "needs-you",
                      label: INBOX_FILTER_LABELS["needs-you"],
                      count: inboxFilterCounts["needs-you"],
                      active: inboxFilter === "needs-you",
                      onClick: () => {
                        setScope("all");
                        setInboxFilter("needs-you");
                      },
                    },
                    {
                      key: "a2u",
                      label: FILTER_LABELS.a2u,
                      count: inboxFilterCounts.a2u,
                      active: inboxFilter === "a2u",
                      onClick: () => {
                        setScope("all");
                        setInboxFilter("a2u");
                      },
                    },
                    {
                      key: "decisions",
                      label: FILTER_LABELS.decisions,
                      count: chipCounts.decisions,
                      active: filter === "decisions",
                      onClick: () => {
                        setScope("all");
                        setFilter("decisions");
                      },
                    },
                    {
                      key: "blockers",
                      label: FILTER_LABELS.blockers,
                      count: chipCounts.blockers,
                      active: filter === "blockers",
                      onClick: () => {
                        setScope("all");
                        setFilter("blockers");
                      },
                    },
                    {
                      key: "projects",
                      label: SCOPE_LABELS.projects,
                      count: scopeCounts.projects,
                      active: scope === "projects" && inboxFilter === "all",
                      onClick: () => {
                        setScope("projects");
                        setInboxFilter("all");
                      },
                    },
                    {
                      key: "companies",
                      label: SCOPE_LABELS.companies,
                      count: scopeCounts.companies,
                      active: scope === "companies" && inboxFilter === "all",
                      onClick: () => {
                        setScope("companies");
                        setInboxFilter("all");
                      },
                    },
                    {
                      key: "archived",
                      label: SCOPE_LABELS.archived,
                      count: scopeCounts.archived,
                      active: scope === "archived" && inboxFilter === "all",
                      onClick: () => {
                        setScope("archived");
                        setInboxFilter("all");
                      },
                    },
                  ]
                ).map((chip) => (
                  <button
                    key={chip.key}
                    type="button"
                    onClick={chip.onClick}
                    aria-pressed={chip.active}
                    className={`${CHIP_CLASS} ${
                      chip.active
                        ? "bg-primary text-primary-foreground elev-1"
                        : chip.count === 0
                          ? // An empty chip is dimmed so it reads as "none", not as
                            // a filter waiting to be tried — but never hidden: a
                            // chip that disappears would take the zero with it.
                            "bg-muted/40 text-muted-foreground/70 hover:text-foreground hover:bg-muted/60"
                          : "bg-muted/60 text-muted-foreground hover:text-foreground hover:bg-muted"
                    }`}
                  >
                    {chip.label}
                    <span
                      className={`text-xs font-bold tabular-nums ${chip.active ? "text-primary-foreground/80" : "text-muted-foreground/80"}`}
                    >
                      {chip.count}
                    </span>
                  </button>
                ))}
              </div>
            )}
            {/* What the filter/search and then the scope hid. The body renders
                `scopedConvs`, so the sentence is measured against it - a
                summary counting the pre-scope list contradicted an empty body
                ("Showing 5 of 12" over "No unread conversations in Direct").
                The filter's own intermediate count is named when the scope
                took more, so both narrowings stay legible. `null` when
                nothing was hidden, so the happy path carries no sentence. */}
            {(() => {
              const hidden = hiddenSummary(convs.length, allConvs.length);
              const scopedHidden = hiddenSummary(
                scopedConvs.length,
                allConvs.length,
              );
              return hidden ? (
                <p
                  className="text-xs text-muted-foreground"
                  data-messages-hidden-summary
                >
                  {scopedHidden ?? hidden}
                  {scopedHidden && scopedHidden !== hidden
                    ? ` (${convs.length} left by the filter, before the scope)`
                    : null}
                </p>
              ) : null;
            })()}
            {/* A decisions/blockers filter can only search history that was
                read. Those rooms are excluded above — excluding them silently
                would read as "no decisions in this workspace", so the count of
                rooms that were never searched is stated beside the filter. */}
            {(filter === "decisions" ||
              filter === "blockers" ||
              filter === "needs-you") &&
              (() => {
                const unsearched = allConvs.filter((c) => {
                  const msgs =
                    c.kind === "group"
                      ? roomMsgs[c.title.slice(2)]
                      : dms.find((d) => d.id === c.id)?.messages;
                  return !msgs;
                }).length;
                return unsearched > 0 ? (
                  <p
                    className="text-xs text-agent-status-attention"
                    data-messages-unsearched
                  >
                    {unsearched} room{unsearched === 1 ? "" : "s"} excluded —{" "}
                    {unsearched === 1 ? "its" : "their"} history has not been
                    read yet, so {unsearched === 1 ? "it was" : "they were"} not
                    searched. Not a clean result.
                  </p>
                ) : null;
              })()}
            {/* An empty A→U list has two possible causes, and they are not the
                same claim: no agent has written to you, or the rows that did
                never reported a recipient (the mailbox mapper stores a missing
                `receiver_name` as ""). Say so when the list is empty, because
                "no inbound mail" would be the wrong of the two. */}
            {filter === "a2u" &&
              convs.length === 0 &&
              dms.length > 0 && (
                <p
                  className="text-xs text-muted-foreground"
                  data-messages-a2u-note
                >
                  A→U counts only mail an agent addressed to you by name. None
                  of the {dms.length} direct thread{dms.length === 1 ? "" : "s"}{" "}
                  read here carries one — a message with no reported recipient is
                  not counted.
                </p>
              )}
            {/* Group creation controls render with the GROUPS section — see
                renderGroupControls — not here in the fixed header. This header
                keeps only the filters and the per-list read failures. */}
            <div className="flex gap-2">
              <div className="relative flex-1 min-w-0">
                <AtSign
                  className="size-3.5 absolute left-2.5 top-1/2 -translate-y-1/2 text-muted-foreground pointer-events-none"
                  aria-hidden="true"
                />
                <input
                  value={newDm}
                  onChange={(e) => setNewDm(e.target.value)}
                  onKeyDown={(e) => {
                    if (e.key === "Enter") startDm();
                  }}
                  placeholder="Message an agent directly…"
                  aria-label="Start direct chat"
                  className={`${inputCls} pl-8`}
                />
              </div>
              <button
                type="button"
                onClick={startDm}
                disabled={!newDm.trim() || !props.threadId}
                className={`size-9 shrink-0 rounded-xl bg-muted/60 border border-border/70 inline-flex items-center justify-center text-muted-foreground hover:text-foreground hover:bg-muted disabled:opacity-40 motion-safe:transition-colors motion-reduce:transition-none dur-fast [@media(pointer:coarse)]:min-h-11 [@media(pointer:coarse)]:min-w-11 ${FOCUS_RING}`}
                title={
                  props.threadId
                    ? "Open a direct chat with this agent"
                    : "Open a chat first — direct threads live inside one"
                }
                aria-label="Open direct chat"
              >
                <UserPlus className="size-4" aria-hidden="true" />
              </button>
            </div>
            {!props.threadId && (
              <p className="text-xs text-muted-foreground">
                A2A chats live inside a conversation — open or start a chat
                to unlock them. Groups work anytime.
              </p>
            )}
          </div>

          {/* Per-list failures: shown as unavailable, never as an empty list. */}
          {(roomsError || dmsError || rosterError) && (
            <div className="px-3 py-2 space-y-2 border-b border-border/60">
              {roomsError && (
                <ErrorBox
                  message={`Group list unavailable — failed to load, not empty. (${roomsError})`}
                  onRetry={() => load()}
                />
              )}
              {dmsError && (
                <ErrorBox
                  message={`A2A threads unavailable — failed to load, not empty. (${dmsError})`}
                  onRetry={() => load()}
                />
              )}
              {rosterError && (
                <ErrorBox
                  message={`Agent roster unavailable — statuses may show as unknown. (${rosterError})`}
                  onRetry={() => load()}
                />
              )}
            </div>
          )}

          <div
            ref={convListRef}
            onKeyDown={onConvKeyDown}
            className="flex-1 overflow-y-auto"
          >
            {loading ? (
              <div className="p-3">
                <SkeletonList rows={5} />
              </div>
            ) : error && convs.length === 0 ? (
              <div className="p-3">
                <ErrorBox message={error} onRetry={() => load()} />
              </div>
            ) : convs.length === 0 && (roomsError || dmsError) ? (
              <div className="p-3">
                <ErrorBox
                  message="Conversations couldn't be loaded — this is a fetch failure, not an empty inbox."
                  onRetry={() => load()}
                />
              </div>
            ) : scopedConvs.length === 0 && allConvs.length > 0 ? (
              /* A filter or scope that hides everything is NOT an empty inbox.
                 The `hiddenSummary` line above already says how many rows are
                 hidden; rendering "No chats yet" under it contradicted that
                 sentence and then prescribed a remedy — create a group — for a
                 problem the operator does not have. The two readings ("you
                 have none" and "you are looking at none") are opposite, so
                 this is a separate state, and each filter names itself. */
              <div className="p-3">
                {search || inboxFilter === null ? (
                  <EmptyState
                    title="Nothing matches this filter"
                    hint={`${allConvs.length} conversation${allConvs.length === 1 ? " is" : "s are"} hidden — this is the filter and search, not an empty inbox.`}
                    action={
                      <Btn
                        variant="ghost"
                        onClick={() => {
                          setFilter("all");
                          setSearch("");
                        }}
                      >
                        Clear filter and search
                      </Btn>
                    }
                  />
                ) : (
                  (() => {
                    const state = inboxEmptyState(scope, inboxFilter ?? "all");
                    return (
                      <EmptyState
                        title={state.title}
                        hint={state.hint}
                        action={
                          <Btn
                            variant="ghost"
                            onClick={() => {
                              setScope(state.nextScope);
                              setInboxFilter(state.nextFilter);
                            }}
                          >
                            {state.actionLabel}
                          </Btn>
                        }
                      />
                    );
                  })()
                )}
              </div>
            ) : convs.length === 0 ? (
              /* No conversations at all — so no Groups section exists to hold
                 the creation controls. This empty state is the one other
                 place they render; the two sites are mutually exclusive. */
              <div className="p-3 space-y-3">
                <EmptyState
                  title="No chats yet"
                  hint="Create a group to get started, or message an agent directly once a chat is open."
                />
                {renderGroupControls()}
              </div>
            ) : (
              /* The inbox's own organization: attention first, then the
                 structural lists. Group creation and the GROUPS lenses render
                 above the sections they act on; an open lens re-lists the
                 groups, so only group rows are dropped from the sections below
                 it - direct threads and the attention trays stay reachable. */
              <>
                {kindSections.map((section) =>
                  section.key === "groups" ? (
                    <div key={section.key}>
                      {renderGroupControls()}
                      {renderGroupTabs()}
                    </div>
                  ) : null,
                )}
                <GroupViewsPanel
                  shown={kindSections.some((section) => section.key === "groups")}
                  labelledBy={groupTabId(groupsTab)}
                >
                {groupsTab !== "all" && scopedGroupRows.length > 0 ? (
                  groupsTab === "working" ? (
                    renderWorkingTab(scopedGroupRows)
                  ) : groupsTab === "tree" ? (
                    treeError ? (
                      <>
                        <div className="p-3">
                          <ErrorBox
                            message={`Group structure unavailable — subgroups could not be read, not empty. (${treeError})`}
                            onRetry={() => load()}
                          />
                        </div>
                        {scopedGroupRows.map(renderConvRow)}
                      </>
                    ) : tree.length > 0 ? (
                      <div className="px-1 py-1.5" aria-label="Group structure">
                        <GroupTreeSidebar
                          embedded
                          nodes={groupVisibleTree}
                          busyByRoom={busyByRoom}
                          errorsByRoom={membersError}
                          activeRoom={sel?.kind === "group" ? sel.name : null}
                          collapsed={collapsed}
                          onToggle={(id) =>
                            setCollapsed((prev) => {
                              const next = new Set(prev);
                              if (next.has(id)) next.delete(id);
                              else next.add(id);
                              return next;
                            })
                          }
                          onOpen={(name) => {
                            exitSearch();
                            // The tree lives inside the inbox sheet at
                            // 768-1023: picking a room is the end of that
                            // sheet's job, exactly as a row selection is.
                            setListSheetOpen(false);
                            openRoom(name);
                          }}
                          onNewSubgroup={(name) => setSubgroupFor(name)}
                          onMerge={setMergingRoom}
                          unreadByRoom={unreadByRoom}
                        />
                      </div>
                    ) : (
                      scopedGroupRows.map(renderConvRow)
                    )
                  ) : (
                    scopedGroupRows.map(renderConvRow)
                  )
                ) : null}
                {/* The lens above re-lists the groups, so only group rows are
                    dropped here: Direct threads, the folded agent-only
                    slice and the attention trays' DM rows stay reachable
                    beside it. */}
                {orderedSections(
                  groupsTab === "all"
                    ? inboxBuckets
                    : withoutGroupRows(inboxBuckets),
                ).map((section) => (
                    <section
                      key={section.key}
                      aria-labelledby={sectionHeadingId(section.key)}
                    >
                      <div className="sticky top-0 z-10 flex items-baseline gap-2 px-3 py-1.5 bg-card/95 backdrop-blur border-b border-border/60">
                        <h3
                          id={sectionHeadingId(section.key)}
                          className="text-xs font-bold uppercase tracking-wider text-muted-foreground"
                        >
                          {section.collapsible ? (
                            <button
                              type="button"
                              onClick={() => setFolded((prev) => ({ ...prev, [section.key]: !sectionIsOpen(section, folded) }))}
                              aria-expanded={sectionIsOpen(section, folded)}
                              aria-controls={sectionBodyId(section.key)}
                              className={`inline-flex items-center gap-1 hover:text-foreground motion-safe:transition-colors motion-reduce:transition-none dur-fast [@media(pointer:coarse)]:min-h-11 ${FOCUS_RING}`}
                            >
                              <ChevronDown
                                className={`size-3 motion-safe:transition-transform motion-reduce:transition-none ${sectionIsOpen(section, folded) ? "" : "-rotate-90"}`}
                                aria-hidden="true"
                              />
                              {section.label}
                            </button>
                          ) : (
                            section.label
                          )}
                        </h3>
                        <span className="text-xs text-muted-foreground/80 tabular-nums">
                          {section.rows.length}
                        </span>
                        {section.key === "direct" && !props.threadId && (
                          <span className="text-xs text-muted-foreground/80">
                            · open a chat to post
                          </span>
                        )}
                      </div>
                      {sectionIsOpen(section, folded) && (
                        <div
                          id={sectionBodyId(section.key)}
                          role="group"
                          aria-labelledby={sectionHeadingId(section.key)}
                        >
                          {section.rows.map((row) => renderConvRow(row.conv))}
                        </div>
                      )}
                    </section>
                  ))}
                </GroupViewsPanel>
              </>
            )}
          </div>
            </nav>
  );
}

/**
 * The GROUPS tablist's panel.
 *
 * The tablist only exists when the inbox holds group rows, so the wrapper is a
 * real `tabpanel` exactly then; otherwise the content renders untouched (a
 * panel labelled by a tab that was never drawn would be a dangling reference).
 */
function GroupViewsPanel(props: {
  shown: boolean;
  labelledBy: string;
  children: ReactNode;
}) {
  if (!props.shown) return <>{props.children}</>;
  return (
    <div
      role="tabpanel"
      id={GROUP_VIEWS_PANEL_ID}
      aria-labelledby={props.labelledBy}
    >
      {props.children}
    </div>
  );
}
