"use client";

import { Compass, ExternalLink, LogOut, Search, Settings } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { BrandLogo } from "@/components/BrandLogo";
import { useBrowserSession } from "@/components/BrowserSessionGate";
import { NotificationsBell } from "@/components/shell/NotificationsBell";
import { UpdateControl } from "@/components/UpdateControl";
import { hasOpenOverlay } from "@/lib/a11y";
import { ANONYMOUS_INITIALS, ANONYMOUS_LABEL, ANONYMOUS_ROLE } from "@/lib/operator";
import { useFloatingMenu } from "@/lib/use-floating-menu";
import type { WorkspaceView } from "@/lib/workspace-view";

export interface WorkspaceTopBarProps {
  onOpenSearch: () => void;
  onOpenSettings: () => void;
  onOpenView?: (view: WorkspaceView) => void;
  gatewayOk: boolean | null;
  /**
   * Whether this bar owns the Ctrl+K chord.
   *
   * The grouped shell also mounts `CommandPaletteHost`, which listens for the
   * same chord. Two owners of one shortcut open two modals at once, so the bar
   * yields while the palette host is present. Defaults to true so the classic
   * shell keeps its shortcut.
   */
  searchShortcutEnabled?: boolean;
  /**
   * The operator's own initials, or `null` when no name is configured.
   *
   * This defaulted to `"MK"`, so every visitor to a fresh install saw a
   * stranger's initials in the account slot. `null` renders a neutral operator
   * glyph instead. See `lib/operator.ts`.
   */
  userInitials?: string | null;
  /** The operator's own name, or `null`. */
  userName?: string | null;
  /**
   * Unread messages across the bot roster, or `null` when nothing measured it.
   *
   * `null` is not zero: the roster only carries `unread_count` when the read
   * asked for the activity projection, so an unknown total must hide the badge
   * rather than render a dot that claims a count nobody took.
   */
  unreadCount?: number | null;
}

export function WorkspaceTopBar(props: WorkspaceTopBarProps) {
  const {
    onOpenSearch,
    onOpenSettings,
    onOpenView,
    gatewayOk,
    searchShortcutEnabled = true,
    userInitials = null,
    userName = null,
    unreadCount = null,
  } = props;
  const [profileOpen, setProfileOpen] = useState(false);
  const profileRef = useRef<HTMLDivElement>(null);
  const browserSession = useBrowserSession();

  // Global Ctrl+K / Cmd+K listener
  useEffect(() => {
    if (!searchShortcutEnabled) return;
    const handleKeyDown = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "k") {
        // A modal owns the keyboard while it is open: opening search behind it
        // would stack a second trap and fight over Escape and the scroll lock.
        if (hasOpenOverlay()) return;
        e.preventDefault();
        onOpenSearch();
      }
    };
    window.addEventListener("keydown", handleKeyDown);
    return () => window.removeEventListener("keydown", handleKeyDown);
  }, [onOpenSearch, searchShortcutEnabled]);

  // The profile panel's dismissal is the app-wide floating-menu behaviour
  // (outside mousedown, Escape with focus returned to the trigger), not a
  // private mousedown listener: the hand-rolled copy here never handled
  // Escape at all, so a keyboard user could open the panel and not close it.
  // In-place panel, so the one root is both refs, exactly as the other
  // chat-shell dropdowns do it.
  useFloatingMenu(profileRef, profileRef, {
    open: profileOpen,
    setOpen: setProfileOpen,
    focusTriggerOnEscape: true,
  });

  return (
    <header
      data-dense-controls=""
      data-lion-pet-keepout=""
      className="h-14 border-b border-border/60 bg-card/60 backdrop-blur-md px-4 flex items-center justify-between gap-4 shrink-0 z-30 select-none"
    >
      {/* Brand logo & workspace label */}
      <div className="flex items-center gap-3 min-w-0 shrink-0">
        <BrandLogo logoSize={28} textClassName="text-sm font-bold text-foreground tracking-tight" />
        {/* The `Lead Agent › Standalone › <conversation>` breadcrumb that used
            to sit here was removed at the operator's request — it read as a
            "file location" in the top bar while the sidebar and the
            conversation header already state the same placement, so it was
            repeating navigation the shell already offered. Its three props
            (`botLabel` / `projectLabel` / `threadLabel`) left with it rather
            than staying as dead props, and `ChatView` no longer computes them
            for this bar. */}
      </div>

      {/* Global omni-search bar (Ctrl+K) */}
      <button
        type="button"
        onClick={onOpenSearch}
        className="flex-1 max-w-lg mx-auto flex items-center justify-between gap-3 px-3.5 py-1.5 rounded-xl border border-border/70 bg-muted/40 hover:bg-muted/70 text-muted-foreground hover:text-foreground text-xs transition-all elev-1 group cursor-pointer focus:outline-none focus:ring-1 focus:ring-primary/40"
        aria-label="Search agents, projects, conversations... Ctrl+K"
        title="Search agents, projects, conversations (Ctrl + K)"
      >
        <div className="flex items-center gap-2.5 truncate">
          <Search className="size-3.5 shrink-0 text-muted-foreground group-hover:text-primary transition-colors" />
          <span className="truncate text-[11px] font-normal">
            Search agents, projects, conversations...
          </span>
        </div>
        <kbd className="hidden md:inline-flex items-center gap-1 px-1.5 py-0.5 rounded border border-border/80 bg-background/80 text-[11px] font-mono text-muted-foreground">
          <span className="text-[11px]">Ctrl</span>+<span>K</span>
        </kbd>
      </button>

      {/* Right controls: Notifications, Settings, User avatar */}
      <div className="flex items-center gap-2 shrink-0">
        {/* Connection status dot */}
        <div
          className="hidden lg:flex items-center gap-1.5 px-2 py-1 rounded-full text-[11px] font-medium bg-muted/40 border border-border/60"
          title={
            gatewayOk === false
              ? "Gateway is offline"
              : gatewayOk
                ? "Gateway connected"
                : "Connecting to Gateway..."
          }
        >
          <span
            className={`size-2 rounded-full ${
              gatewayOk === false
                ? "bg-destructive animate-pulse"
                : gatewayOk
                  ? "bg-emerald-500"
                  : "bg-amber-400 animate-pulse"
            }`}
          />
          <span className="text-muted-foreground text-[11px]">
            {gatewayOk === false ? "Offline" : gatewayOk ? "Online" : "Connecting"}
          </span>
        </div>

        {/* Update state belongs where every view can see it: it used to mount
            only in the per-section header, which is not rendered in the chat
            view at all, so an available update was invisible on the screen a
            user actually spends their time on. This bar is the one header all
            views share. */}
        <UpdateControl />

        {/* Notification delivery belongs where every view can receive it. This
            component is not just a panel: mounting it is what runs
            `primeNotificationAudio()` and the 20s poll, so an agent's message
            raises a toast and a chime only while it is on screen. It used to
            live in the Messages section header, which does not render in the
            chat view at all -- so on the screen a user actually spends their
            time, a message landed, was recorded, and was announced nowhere.
            That is the same trap `UpdateControl` above already had.
            It is also the ONLY bell in this bar now: a second, hand-rolled
            `<Bell>` toggle used to sit beside it carrying nothing but a
            gateway status card, so two icons both labelled "Notifications"
            competed for the same meaning. Its gateway card and its roster
            unread dot are passed in below as `gatewayOk` / `teamUnread` and
            render inside this one panel instead. */}
        <NotificationsBell gatewayOk={gatewayOk} teamUnread={unreadCount} />

        {/* Settings button */}
        <button
          type="button"
          onClick={onOpenSettings}
          className="p-2 rounded-xl text-muted-foreground hover:text-foreground hover:bg-muted/60 transition-colors"
          title="Open Settings"
          aria-label="Open Settings"
        >
          <Settings className="size-4" />
        </button>

        {/* User avatar circle */}
        <div className="relative" ref={profileRef}>
          <button
            type="button"
            onClick={() => setProfileOpen((v) => !v)}
            className="size-8 rounded-full bg-primary text-primary-foreground font-bold text-xs flex items-center justify-center elev-1 hover:opacity-90 transition-opacity ring-2 ring-background focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/70"
            title={userName ? `Operator: ${userName}` : `${ANONYMOUS_LABEL} — no name configured`}
            aria-label={userName ? `Operator profile: ${userName}` : "Operator profile menu"}
            aria-expanded={profileOpen}
            aria-controls={profileOpen ? "operator-profile-menu" : undefined}
          >
            {userInitials || ANONYMOUS_INITIALS}
          </button>

          {profileOpen && (
            <div
              id="operator-profile-menu"
              className="absolute right-0 mt-2 w-56 rounded-2xl border border-border bg-card elev-3 p-2 text-xs z-50 animate-in fade-in zoom-in-95 dur-fast"
            >
              {/* Both lines used to be invented: the name was `"MK"`, and the
                  role read "Operator • Lead Administrator" as a flat string
                  regardless of whether anything had authorised anything. Phoenix
                  has no role model, so the line now says only what is true — a
                  local operator — and an absent name falls back to the generic
                  label with a pointer at the one place it can be set. */}
              <div className="px-2 py-1.5 border-b border-border/60 mb-1">
                <p className="font-semibold text-foreground text-xs">
                  {userName || ANONYMOUS_LABEL}
                </p>
                <p className="text-[11px] text-muted-foreground truncate">
                  {browserSession?.session?.roles?.join(", ") || ANONYMOUS_ROLE}
                </p>
                {browserSession?.session?.email && (
                  <p className="text-[11px] text-muted-foreground truncate">
                    {browserSession.session.email}
                  </p>
                )}
                {!userName && (
                  <button
                    type="button"
                    onClick={() => {
                      setProfileOpen(false);
                      onOpenSettings();
                    }}
                    className="mt-1 text-[11px] text-primary hover:underline text-left"
                  >
                    Set your name in Settings
                  </button>
                )}
              </div>
              <button
                type="button"
                onClick={() => {
                  setProfileOpen(false);
                  onOpenSettings();
                }}
                className="w-full flex items-center gap-2 px-2.5 py-1.5 rounded-lg hover:bg-muted text-muted-foreground hover:text-foreground text-left text-xs transition-colors"
              >
                <Settings className="size-3.5" /> Workspace Settings
              </button>
              {onOpenView && (
                <button
                  type="button"
                  onClick={() => {
                    setProfileOpen(false);
                    onOpenView("overview");
                  }}
                  className="w-full flex items-center gap-2 px-2.5 py-1.5 rounded-lg hover:bg-muted text-muted-foreground hover:text-foreground text-left text-xs transition-colors"
                >
                  <Compass className="size-3.5" /> Overview atlas
                </button>
              )}
              {onOpenView && (
                <button
                  type="button"
                  onClick={() => {
                    setProfileOpen(false);
                    onOpenView("system");
                  }}
                  className="w-full flex items-center gap-2 px-2.5 py-1.5 rounded-lg hover:bg-muted text-muted-foreground hover:text-foreground text-left text-xs transition-colors"
                >
                  <ExternalLink className="size-3.5" /> System Monitor
                </button>
              )}
              {browserSession?.session.kind === "session" && (
                <button
                  type="button"
                  disabled={browserSession.signingOut}
                  onClick={() => void browserSession.signOut()}
                  className="w-full flex items-center gap-2 px-2.5 py-1.5 rounded-lg hover:bg-muted text-muted-foreground hover:text-foreground text-left text-xs disabled:opacity-40"
                >
                  <LogOut className="size-3.5" />{" "}
                  {browserSession.signingOut ? "Signing out…" : "Sign out"}
                </button>
              )}
              {browserSession?.error && (
                <p role="alert" className="px-2 py-1 text-xs text-destructive">
                  {browserSession.error}
                </p>
              )}
            </div>
          )}
        </div>
      </div>
    </header>
  );
}
