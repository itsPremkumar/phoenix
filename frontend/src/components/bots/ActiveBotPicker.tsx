"use client";

import { type KeyboardEvent, useEffect, useRef, useState } from "react";
import { type BotProfile, botDisplayName, botInitials } from "@/types/bots";
import { DEFAULT_AGENT_AVATAR, DEFAULT_AGENT_NAME } from "@/lib/default-agent";
import { totalRuns, uniqueDepartments } from "@/lib/bots";
import { ChevronDown, Search, Check, Sparkles } from "lucide-react";

interface ActiveBotPickerProps {
  bots: BotProfile[];
  activeBot: BotProfile | null;
  onPick: (bot: BotProfile | null) => void;
}

/**
 * Bot-first organization dropdown: search across all bots, grouped by
 * department with live status. Picking a bot scopes history + projects to it.
 */
export function ActiveBotPicker({ bots, activeBot, onPick }: ActiveBotPickerProps) {
  const [open, setOpen] = useState(false);
  const [search, setSearch] = useState("");
  const [activeIndex, setActiveIndex] = useState(0);
  const rootRef = useRef<HTMLDivElement>(null);
  const searchRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    const onDoc = (e: MouseEvent) => {
      if (rootRef.current && !rootRef.current.contains(e.target as Node)) setOpen(false);
    };
    document.addEventListener("mousedown", onDoc);
    return () => document.removeEventListener("mousedown", onDoc);
  }, []);

  // Opening is an event, so the reset and the focus move happen in the handler
  // that opens the menu rather than in an effect watching `open`.
  const openMenu = () => {
    setOpen(true);
    setSearch("");
    setActiveIndex(0);
    window.setTimeout(() => searchRef.current?.focus(), 30);
  };
  const closeMenu = () => setOpen(false);

  const q = search.trim().toLowerCase();
  const filtered = bots.filter((b) => {
    if (!q) return true;
    return `${b.name} ${b.display_name} ${b.role} ${b.department} ${(b.capabilities || []).join(" ")}`.toLowerCase().includes(q);
  });
  const departments = uniqueDepartments(filtered);
  const groups = departments.map((dept) => ({
    dept,
    bots: filtered.filter((b) => (b.department || "general") === dept),
  }));

  // The composite widget's rows in render order: the lead agent, then each
  // department's bots. Arrow keys move `activeIndex` over exactly this list and
  // the input points at the active row with `aria-activedescendant`.
  const options: Array<BotProfile | null> = [null, ...groups.flatMap((group) => group.bots)];
  const indexOf = new Map<BotProfile | null, number>();
  options.forEach((option, index) => {
    indexOf.set(option, index);
  });
  const optionId = (bot: BotProfile | null) => `active-bot-option-${bot ? bot.name : "lead"}`;
  const listboxId = "active-bot-listbox";

  const setActive = (index: number) => {
    setActiveIndex(index);
    const option = options[index];
    if (option !== undefined) {
      document.getElementById(optionId(option))?.scrollIntoView({ block: "nearest" });
    }
  };

  const move = (delta: number) => {
    if (options.length === 0) return;
    const start = activeIndex < 0 ? (delta > 0 ? -1 : 0) : activeIndex;
    setActive((start + delta + options.length) % options.length);
  };

  const onSearchKeyDown = (event: KeyboardEvent<HTMLInputElement>) => {
    if (event.key === "ArrowDown") {
      event.preventDefault();
      move(1);
    } else if (event.key === "ArrowUp") {
      event.preventDefault();
      move(-1);
    } else if (event.key === "Home") {
      event.preventDefault();
      if (options.length > 0) setActive(0);
    } else if (event.key === "End") {
      event.preventDefault();
      if (options.length > 0) setActive(options.length - 1);
    } else if (event.key === "Enter") {
      event.preventDefault();
      const picked = options[activeIndex] ?? filtered[0] ?? null;
      onPick(picked);
      setOpen(false);
    } else if (event.key === "Escape") {
      setOpen(false);
    }
  };

  const statusDot = (s: string | null) =>
    s === "active" ? "bg-agent-status-online" : s === "paused" ? "bg-agent-status-paused" : "bg-muted-foreground/40";

  return (
    <div ref={rootRef} className="relative">
      <button
        type="button"
        onClick={() => (open ? closeMenu() : openMenu())}
        aria-haspopup="listbox"
        aria-expanded={open}
        title="Choose who answers — each bot keeps its own history and projects"
        className="flex items-center gap-2 text-xs bg-muted/60 border border-border/80 rounded-lg pl-1.5 pr-2 py-1 font-medium hover:border-primary/50 focus:outline-none focus:ring-1 focus:ring-primary/40 max-w-56"
      >
        <span className="size-6 rounded-md bg-primary/10 text-primary flex items-center justify-center text-xs font-bold overflow-hidden shrink-0">
          {activeBot ? (
            activeBot.avatar ? <span>{activeBot.avatar}</span> : <span className="text-xs">{botInitials(activeBot)}</span>
          ) : (
            <img src={DEFAULT_AGENT_AVATAR} alt="" className="size-6 rounded-md object-cover ring-1 ring-white/15" />
          )}
        </span>
        <span className="truncate">{activeBot ? botDisplayName(activeBot) : DEFAULT_AGENT_NAME}</span>
        <span className="text-xs text-muted-foreground hidden sm:inline">{bots.length} bots</span>
        <ChevronDown className={`size-3.5 text-muted-foreground transition-transform ${open ? "rotate-180" : ""}`} />
      </button>

      {open && (
        <div className="absolute right-0 mt-1.5 w-80 max-w-[90vw] rounded-2xl border border-border bg-card elev-3 z-50 overflow-hidden" role="listbox" id={listboxId} aria-label="Choose a bot">
          <div className="p-2 border-b border-border/60">
            <div className="relative">
              <Search className="size-3.5 absolute left-2.5 top-1/2 -translate-y-1/2 text-muted-foreground" />
              <input
                ref={searchRef}
                value={search}
                onChange={(e) => {
                  setSearch(e.target.value);
                  setActiveIndex(0);
                }}
                onKeyDown={onSearchKeyDown}
                aria-controls={listboxId}
                aria-activedescendant={activeIndex >= 0 ? optionId(options[activeIndex] ?? null) : undefined}
                aria-autocomplete="list"
                placeholder={`Search ${bots.length} bots…`}
                aria-label="Search bots"
                className="w-full bg-muted/50 border border-border/60 rounded-xl pl-8 pr-2.5 py-1.5 text-xs focus:outline-none focus:ring-1 focus:ring-primary/40"
              />
            </div>
          </div>

          <div className="max-h-80 overflow-y-auto p-1.5">
            {/* Lead agent first */}
            <button
              type="button"
              role="option"
              id={optionId(null)}
              tabIndex={-1}
              aria-selected={!activeBot}
              onMouseEnter={() => setActive(0)}
              onClick={() => {
                onPick(null);
                setOpen(false);
              }}
              className={`w-full flex items-center gap-2.5 px-2.5 py-2 rounded-xl text-left hover:bg-muted/60 ${!activeBot ? "bg-primary/10" : ""}`}
            >
              <span className="size-8 rounded-lg bg-secondary flex items-center justify-center shrink-0">
                <Sparkles className="size-4 text-primary" />
              </span>
              <span className="flex-1 min-w-0">
                <span className="block text-xs font-semibold">{DEFAULT_AGENT_NAME}</span>
                <span className="block text-xs text-muted-foreground truncate">Auto-routes • sees all conversations</span>
              </span>
              {!activeBot && <Check className="size-4 text-primary shrink-0" />}
            </button>

            {groups.map(({ dept, bots: departmentBots }) => (
              <div key={dept}>
                <p className="px-2.5 pt-2 pb-1 text-xs font-bold uppercase tracking-wider text-muted-foreground">
                  {dept} ({departmentBots.length})
                </p>
                {departmentBots.map((b) => {
                  const selected = activeBot?.name === b.name;
                  // Measured `total_runs`; the tooltip must not claim "0 tasks"
                  // when the Gateway reported no counter at all.
                  const total = totalRuns(b);
                  const totalLabel = total !== null ? `${total} tasks` : "tasks not measured";
                  return (
                    <button
                      key={b.name}
                      type="button"
                      role="option"
                      id={optionId(b)}
                      tabIndex={-1}
                      aria-selected={selected}
                      onMouseEnter={() => setActive(indexOf.get(b) ?? -1)}
                      onClick={() => {
                        onPick(b);
                        setOpen(false);
                      }}
                      className={`w-full flex items-center gap-2.5 px-2.5 py-2 rounded-xl text-left hover:bg-muted/60 ${selected ? "bg-primary/10" : ""}`}
                      title={`${b.role} • reputation ${b.reputation_score != null ? b.reputation_score.toFixed(2) : "unverified"} • ${totalLabel}`}
                    >
                      <span className="relative size-8 rounded-lg bg-primary/10 text-primary flex items-center justify-center text-sm font-bold shrink-0 overflow-hidden">
                        {b.avatar ? <span>{b.avatar}</span> : <span className="text-xs">{botInitials(b)}</span>}
                        <span className={`absolute -bottom-0.5 -right-0.5 size-2.5 rounded-full border-2 border-card ${statusDot(b.status)}`} />
                      </span>
                      <span className="flex-1 min-w-0">
                        <span className="block text-xs font-semibold truncate">{botDisplayName(b)}</span>
                        <span className="block text-xs text-muted-foreground truncate">{b.role}</span>
                      </span>
                      {total !== null && total > 0 && <span className="text-xs font-mono text-muted-foreground shrink-0">{total}</span>}
                      {selected && <Check className="size-4 text-primary shrink-0" />}
                    </button>
                  );
                })}
              </div>
            ))}

            {filtered.length === 0 && (
              <p className="text-center text-xs text-muted-foreground py-6">No bots match “{search}”.</p>
            )}
          </div>

          <p className="px-3 py-2 text-xs text-muted-foreground border-t border-border/60">
            Each bot keeps separate history & projects. Shared projects show every bot's part.
          </p>
        </div>
      )}
    </div>
  );
}
