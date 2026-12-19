"use client";

import { useState, useEffect, useMemo, useRef } from "react";
import { Search, X, Folder, MessageSquare, Plus, Settings, ArrowRight, Code2 } from "lucide-react";
import type { BotProfile } from "@/types/bots";
import { botDisplayName } from "@/types/bots";
import type { Project } from "@/lib/projects";
import { projectStatusText } from "@/lib/chat-shell";
import type { Thread } from "@/types/chat";
import { threadTitle } from "@/lib/threads-ext";

/**
 * The first label that is not blank.
 *
 * Omnisearch rows are allowed to carry missing text (a bot with no display
 * name, a project whose name never arrived), and a button whose only content
 * is an icon has no accessible name at all. Callers fall through to an
 * identifier and then to a stated placeholder, so no result is ever nameless.
 */
function firstLabel(...labels: Array<string | null | undefined>): string {
  for (const label of labels) {
    const trimmed = (label ?? "").trim();
    if (trimmed) return trimmed;
  }
  return "";
}

export interface OmnisearchModalProps {
  isOpen: boolean;
  onClose: () => void;
  bots: BotProfile[];
  projects: Project[];
  threads: Thread[];
  onSelectBot: (bot: BotProfile | null) => void;
  onSelectProject: (projectId: string | null) => void;
  onSelectThread: (threadId: string) => void;
  onNewConversation: () => void;
  onNewProject: () => void;
  onOpenSettings: () => void;
}

export function OmnisearchModal({
  isOpen,
  onClose,
  bots,
  projects,
  threads,
  onSelectBot,
  onSelectProject,
  onSelectThread,
  onNewConversation,
  onNewProject,
  onOpenSettings,
}: OmnisearchModalProps) {
  const [query, setQuery] = useState("");
  const inputRef = useRef<HTMLInputElement>(null);
  const panelRef = useRef<HTMLDialogElement>(null);
  // Focus belongs back on whatever opened the palette: without this the
  // keyboard user is dropped on <body> every time they dismiss it.
  const returnFocusRef = useRef<HTMLElement | null>(null);

  // A fresh open starts from an empty query, derived during render (the
  // documented adjust-state pattern); focus is DOM work and stays in the
  // effect below.
  const [wasOpen, setWasOpen] = useState(isOpen);
  if (isOpen !== wasOpen) {
    setWasOpen(isOpen);
    if (isOpen) setQuery("");
  }

  useEffect(() => {
    if (isOpen) {
      returnFocusRef.current = document.activeElement instanceof HTMLElement ? document.activeElement : null;
      const timer = setTimeout(() => inputRef.current?.focus(), 50);
      return () => clearTimeout(timer);
    }
    if (returnFocusRef.current) {
      returnFocusRef.current.focus();
      returnFocusRef.current = null;
    }
    return undefined;
  }, [isOpen]);

  useEffect(() => {
    if (!isOpen) return;
    /** Every tab stop inside the panel, in DOM order. */
    const stops = () =>
      Array.from(
        panelRef.current?.querySelectorAll<HTMLElement>("button, input, a[href], [tabindex]:not([tabindex='-1'])") ?? [],
      ).filter((el) => !el.hasAttribute("disabled"));
    const handleKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        onClose();
        return;
      }
      // Arrow keys walk the result list: the palette never told a screen
      // reader it was a dialog and never offered a way to move through results
      // without leaving the widget, so Tab escaped into the page behind it.
      if (e.key === "ArrowDown" || e.key === "ArrowUp") {
        const stopsInPanel = stops();
        if (stopsInPanel.length === 0) return;
        e.preventDefault();
        const current = stopsInPanel.indexOf(document.activeElement as HTMLElement);
        const next =
          e.key === "ArrowDown"
            ? (current + 1) % stopsInPanel.length // -1 + 1 = 0: arrows from the body reach the first result
            : current <= 0
              ? stopsInPanel.length - 1
              : current - 1;
        stopsInPanel[next]?.focus();
        return;
      }
      if (e.key !== "Tab") return;
      const stopsInPanel = stops();
      if (stopsInPanel.length === 0) return;
      const first = stopsInPanel[0];
      const last = stopsInPanel[stopsInPanel.length - 1];
      if (!first || !last) return;
      const active = document.activeElement;
      if (!e.shiftKey && active === last) {
        e.preventDefault();
        first.focus();
      } else if (e.shiftKey && (active === first || !stopsInPanel.includes(active as HTMLElement))) {
        e.preventDefault();
        last.focus();
      }
    };
    window.addEventListener("keydown", handleKeyDown);
    return () => window.removeEventListener("keydown", handleKeyDown);
  }, [isOpen, onClose]);

  const q = query.trim().toLowerCase();

  const filteredBots = useMemo(() => {
    if (!q) return bots.slice(0, 6);
    return bots.filter(
      (b) =>
        b.name.toLowerCase().includes(q) ||
        (b.display_name?.toLowerCase().includes(q)) ||
        (b.role?.toLowerCase().includes(q)),
    );
  }, [bots, q]);

  const filteredProjects = useMemo(() => {
    if (!q) return projects.slice(0, 5);
    return projects.filter(
      (p) =>
        (p.name?.toLowerCase().includes(q)) ||
        p.id.toLowerCase().includes(q),
    );
  }, [projects, q]);

  const filteredThreads = useMemo(() => {
    if (!q) return threads.slice(0, 5);
    return threads.filter((t) => {
      const title = threadTitle(t as unknown as Record<string, unknown>).toLowerCase();
      return title.includes(q) || t.thread_id.toLowerCase().includes(q);
    });
  }, [threads, q]);

  // The empty-query caps are a deliberate first-paint budget, but a cap with
  // no count implies "these are all of them". Each capped section says how
  // many it is holding back instead of truncating silently.
  const hidden = (total: number, shown: number) => (q ? 0 : Math.max(0, total - shown));

  if (!isOpen) return null;

  return (
    <div className="fixed inset-0 z-50 flex items-start justify-center pt-20 px-4 animate-in fade-in dur-fast">
      {/* The backdrop is its own control instead of a click handler on the
          overlay: a real button is reachable from the keyboard, and the panel
          no longer needs to stop propagation because it is a sibling. */}
      <button
        type="button"
        aria-label="Close search"
        className="absolute inset-0 bg-background/80 backdrop-blur-sm"
        onClick={onClose}
      ></button>
      <dialog
        ref={panelRef}
        open
        aria-modal="true"
        aria-label="Search agents, projects and conversations"
        className="relative m-0 w-full max-w-2xl rounded-2xl border border-border bg-card elev-3 overflow-hidden flex flex-col max-h-[75vh] animate-in zoom-in-95 dur-fast text-inherit"
      >
        {/* Search header input */}
        <div className="flex items-center gap-3 px-4 py-3 border-b border-border/60 bg-muted/20">
          <Search className="size-4 shrink-0 text-muted-foreground" />
          <input
            ref={inputRef}
            type="text"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder="Search agents, projects, conversations, actions..."
            className="flex-1 bg-transparent text-sm text-foreground placeholder:text-muted-foreground focus:outline-none"
            aria-label="Omni-search"
          />
          {query && (
            <button
              type="button"
              onClick={() => setQuery("")}
              aria-label="Clear search"
              className="p-1 rounded-md text-muted-foreground hover:text-foreground"
            >
              <X className="size-3.5" aria-hidden="true" />
            </button>
          )}
          <kbd className="px-1.5 py-0.5 rounded border border-border text-[11px] font-mono text-muted-foreground">
            ESC
          </kbd>
        </div>

        {/* Results container */}
        <div className="overflow-y-auto p-3 space-y-4">
          {/* Quick Actions */}
          <div>
            <p className="px-2 pb-1.5 text-[11px] font-semibold uppercase tracking-wider text-muted-foreground">
              Quick Actions
            </p>
            <div className="grid grid-cols-1 sm:grid-cols-3 gap-1.5">
              <button
                type="button"
                onClick={() => {
                  onClose();
                  onNewConversation();
                }}
                aria-label="New Conversation"
                className="flex items-center gap-2 px-3 py-2 rounded-xl bg-muted/40 hover:bg-primary/10 hover:text-primary text-xs font-medium text-left transition-colors"
              >
                <Plus className="size-3.5 text-primary" aria-hidden="true" />
                <span>New Conversation</span>
              </button>
              <button
                type="button"
                onClick={() => {
                  onClose();
                  onNewProject();
                }}
                aria-label="New Project"
                className="flex items-center gap-2 px-3 py-2 rounded-xl bg-muted/40 hover:bg-primary/10 hover:text-primary text-xs font-medium text-left transition-colors"
              >
                <Folder className="size-3.5 text-primary" aria-hidden="true" />
                <span>New Project</span>
              </button>
              <button
                type="button"
                onClick={() => {
                  onClose();
                  onOpenSettings();
                }}
                aria-label="Settings"
                className="flex items-center gap-2 px-3 py-2 rounded-xl bg-muted/40 hover:bg-primary/10 hover:text-primary text-xs font-medium text-left transition-colors"
              >
                <Settings className="size-3.5 text-primary" aria-hidden="true" />
                <span>Settings</span>
              </button>
            </div>
          </div>

          {/* AI Agents section */}
          {filteredBots.length > 0 && (
            <div>
              <p className="px-2 pb-1.5 text-[11px] font-semibold uppercase tracking-wider text-muted-foreground flex items-center justify-between">
                <span>AI Agents ({filteredBots.length})</span>
                <span className="text-[9px] font-normal lowercase">Select to switch bot</span>
              </p>
              <div className="space-y-1">
                {filteredBots.map((bot) => (
                  <button
                    key={bot.name}
                    type="button"
                    onClick={() => {
                      onClose();
                      onSelectBot(bot);
                    }}
                    aria-label={`Switch to agent ${firstLabel(botDisplayName(bot), bot.name) || "unnamed agent"}`}
                    className="w-full flex items-center justify-between gap-3 px-3 py-2 rounded-xl hover:bg-muted/60 text-left transition-colors group"
                  >
                    <div className="flex items-center gap-2.5 min-w-0">
                      <div className="size-7 rounded-lg bg-primary/10 text-primary flex items-center justify-center font-bold text-xs shrink-0" aria-hidden="true">
                        {bot.avatar || <Code2 className="size-3.5" />}
                      </div>
                      <div className="truncate">
                        <span className="text-xs font-semibold text-foreground group-hover:text-primary transition-colors">
                          {botDisplayName(bot)}
                        </span>
                        <span className="text-[11px] text-muted-foreground ml-2 truncate">
                          {bot.role || "Autonomous Specialist"}
                        </span>
                      </div>
                    </div>
                    <ArrowRight className="size-3.5 text-muted-foreground opacity-0 group-hover:opacity-100 transition-opacity" aria-hidden="true" />
                  </button>
                ))}
              </div>
              {hidden(bots.length, filteredBots.length) > 0 && (
                <p className="px-2 pt-1.5 text-[11px] text-muted-foreground">
                  +{hidden(bots.length, filteredBots.length)} more agents — type to search all
                </p>
              )}
            </div>
          )}

          {/* Projects section */}
          {filteredProjects.length > 0 && (
            <div>
              <p className="px-2 pb-1.5 text-[11px] font-semibold uppercase tracking-wider text-muted-foreground flex items-center justify-between">
                <span>Projects ({filteredProjects.length})</span>
                <span className="text-[9px] font-normal lowercase">Select to scope workspace</span>
              </p>
              <div className="space-y-1">
                {filteredProjects.map((p) => (
                  <button
                    key={p.id}
                    type="button"
                    onClick={() => {
                      onClose();
                      onSelectProject(p.id);
                    }}
                    aria-label={`Scope workspace to ${firstLabel(p.name, p.id) || "unnamed project"}`}
                    className="w-full flex items-center justify-between gap-3 px-3 py-2 rounded-xl hover:bg-muted/60 text-left transition-colors group"
                  >
                    <div className="flex items-center gap-2.5 min-w-0">
                      <Folder className="size-4 text-primary shrink-0" aria-hidden="true" />
                      <div className="truncate">
                        <span className="text-xs font-medium text-foreground">{p.name || p.id}</span>
                        <span className="text-[11px] text-muted-foreground ml-2 font-mono">
                          {projectStatusText(p.status)}
                        </span>
                      </div>
                    </div>
                    <ArrowRight className="size-3.5 text-muted-foreground opacity-0 group-hover:opacity-100 transition-opacity" aria-hidden="true" />
                  </button>
                ))}
              </div>
              {hidden(projects.length, filteredProjects.length) > 0 && (
                <p className="px-2 pt-1.5 text-[11px] text-muted-foreground">
                  +{hidden(projects.length, filteredProjects.length)} more projects — type to search all
                </p>
              )}
            </div>
          )}

          {/* Conversations section */}
          {filteredThreads.length > 0 && (
            <div>
              <p className="px-2 pb-1.5 text-[11px] font-semibold uppercase tracking-wider text-muted-foreground flex items-center justify-between">
                <span>Recent Conversations ({filteredThreads.length})</span>
              </p>
              <div className="space-y-1">
                {filteredThreads.map((t) => (
                  <button
                    key={t.thread_id}
                    type="button"
                    onClick={() => {
                      onClose();
                      onSelectThread(t.thread_id);
                    }}
                    aria-label={`Open conversation ${firstLabel(threadTitle(t as unknown as Record<string, unknown>), t.thread_id) || "untitled"}`}
                    className="w-full flex items-center justify-between gap-3 px-3 py-2 rounded-xl hover:bg-muted/60 text-left transition-colors group"
                  >
                    <div className="flex items-center gap-2.5 min-w-0">
                      <MessageSquare className="size-3.5 text-muted-foreground shrink-0" aria-hidden="true" />
                      <span className="text-xs text-foreground truncate">
                        {threadTitle(t as unknown as Record<string, unknown>)}
                      </span>
                    </div>
                    <span className="text-[11px] text-muted-foreground font-mono shrink-0">
                      {t.thread_id.slice(0, 8)}
                    </span>
                  </button>
                ))}
              </div>
              {hidden(threads.length, filteredThreads.length) > 0 && (
                <p className="px-2 pt-1.5 text-[11px] text-muted-foreground">
                  +{hidden(threads.length, filteredThreads.length)} more conversations — type to search all
                </p>
              )}
            </div>
          )}

          {filteredBots.length === 0 && filteredProjects.length === 0 && filteredThreads.length === 0 && (
            <div className="py-8 text-center text-muted-foreground text-xs">
              No matching agents, projects or conversations found for &ldquo;{query}&rdquo;.
            </div>
          )}
        </div>
      </dialog>
    </div>
  );
}
