import { Archive, ArrowUpRight, FlaskConical, MoreHorizontal, PencilLine, RefreshCw, Trash2 } from "lucide-react";
import { useEffect, useRef, useState, type ReactNode } from "react";

import { Button } from "@/components/primitives/Button";
import { botFaceDataUrl } from "@/lib/bot-face";
import { botDisplayName, type BotProfile } from "@/types/bots";

import { BotStatusBadge } from "../detail-primitives";

/** A quiet chip for facts that have no status vocabulary of their own. */
const CHIP =
  "inline-flex items-center rounded-full border border-border/60 bg-muted/40 px-2 py-0.5 text-xs font-medium text-muted-foreground";

/** One row in the overflow menu. Destructive rows wear the danger tone. */
function MenuItem(props: {
  icon: ReactNode;
  label: string;
  onClick: () => void;
  disabled?: boolean;
  destructive?: boolean;
}) {
  return (
    <button
      type="button"
      role="menuitem"
      onClick={props.onClick}
      disabled={props.disabled}
      className={`flex w-full items-center gap-2 rounded-lg px-2 py-1.5 text-left text-xs disabled:opacity-40 ${
        props.destructive
          ? "text-destructive hover:bg-destructive/10"
          : "text-foreground hover:bg-muted/60"
      }`}
    >
      {props.icon}
      {props.label}
    </button>
  );
}

export interface AgentHubHeaderProps {
  name: string;
  bot: BotProfile | null;
  /** The smoke chip, composed by the page so the badge stays in its one owner. */
  smokeBadge?: ReactNode;
  smokeBusy: boolean;
  deleteBusy: boolean;
  confirmingDelete: boolean;
  archiveBusy: boolean;
  confirmingArchive: boolean;
  onOpenChat: () => void;
  onEdit: () => void;
  onRunSmoke: () => void;
  onRefresh: () => void;
  onRequestDelete: () => void;
  onConfirmDelete: () => void;
  onCancelDelete: () => void;
  onRequestArchive: () => void;
  onConfirmArchive: () => void;
  onCancelArchive: () => void;
}

/**
 * The Agent Hub header: the bot's face and the page's only h1, the handle, a
 * chip row of identity facts, and every action the page owns.
 *
 * Hierarchy is deliberate: one primary action (Open chat), one secondary
 * (Edit), and everything else behind a More menu - archive and delete stay
 * destructive inside it, each with its own confirmation, so a mis-click on
 * the page can never retire a bot. The handle line renders only when it
 * differs from the display name; repeating "copywriter / copywriter" told the
 * operator nothing.
 *
 * Everything here is a control over a read that lives in the page, so the
 * header takes callbacks and disabled state rather than reading anything
 * itself. The avatar is a neutral tile on purpose - the old indigo gradient
 * was decoration that encoded nothing and fought the bot's own generated face.
 */
export function AgentHubHeader({
  name,
  bot,
  smokeBadge,
  smokeBusy,
  deleteBusy,
  confirmingDelete,
  archiveBusy,
  confirmingArchive,
  onOpenChat,
  onEdit,
  onRunSmoke,
  onRefresh,
  onRequestDelete,
  onConfirmDelete,
  onCancelDelete,
  onRequestArchive,
  onConfirmArchive,
  onCancelArchive,
}: AgentHubHeaderProps) {
  const [menuOpen, setMenuOpen] = useState(false);
  const menuRef = useRef<HTMLDivElement>(null);
  const displayName = bot ? botDisplayName(bot) : name;
  const handle = displayName.trim().toLowerCase() === name.trim().toLowerCase() ? null : name;

  // A press anywhere outside the menu dismisses it; so does a confirmed action.
  useEffect(() => {
    if (!menuOpen) return;
    const onPointerDown = (event: PointerEvent) => {
      if (event.target instanceof Node && menuRef.current?.contains(event.target)) return;
      setMenuOpen(false);
    };
    document.addEventListener("pointerdown", onPointerDown);
    return () => document.removeEventListener("pointerdown", onPointerDown);
  }, [menuOpen]);

  const close = () => setMenuOpen(false);

  return (
    <header className="flex flex-wrap items-start gap-4">
      <div className="flex size-16 shrink-0 items-center justify-center overflow-hidden rounded-2xl border border-border/60 bg-muted text-lg font-semibold text-muted-foreground">
        {bot ? (
          <img src={botFaceDataUrl(bot.name)} alt="" className="size-16 object-cover" />
        ) : (
          <span aria-hidden="true">?</span>
        )}
      </div>

      <div className="min-w-0 flex-1">
        <h1 className="text-3xl font-semibold tracking-tight">{displayName}</h1>
        {handle ? <p className="mt-0.5 font-mono text-xs text-muted-foreground">{handle}</p> : null}
        <div className="mt-2 flex flex-wrap items-center gap-1.5">
          <BotStatusBadge status={bot?.status ?? null} />
          {bot?.role ? <span className={CHIP}>{bot.role}</span> : null}
          {bot?.department ? <span className={CHIP}>{bot.department}</span> : null}
          {smokeBadge}
        </div>
      </div>

      <div className="flex w-full flex-wrap items-center gap-2 sm:w-auto sm:justify-end">
        <Button size="sm" onClick={onOpenChat}>
          Open chat <ArrowUpRight className="size-3.5" aria-hidden="true" />
        </Button>
        <Button
          size="sm"
          variant="secondary"
          onClick={onEdit}
          disabled={!bot}
          title={bot ? "Edit this bot's profile" : "The profile could not be read, so there is nothing to edit"}
        >
          <PencilLine className="size-3.5" aria-hidden="true" /> Edit
        </Button>

        <div ref={menuRef} className="relative">
          <Button
            size="sm"
            variant="ghost"
            aria-haspopup="menu"
            aria-expanded={menuOpen}
            onClick={() => setMenuOpen((open) => !open)}
            title="More bot actions"
          >
            <MoreHorizontal className="size-3.5" aria-hidden="true" /> More
          </Button>

          {menuOpen && (
            <div
              role="menu"
              aria-label="More bot actions"
              className="absolute right-0 top-full z-20 mt-1 w-64 space-y-0.5 rounded-xl border border-border/70 bg-popover p-1 elev-3"
            >
              <MenuItem
                icon={<FlaskConical className="size-3.5" aria-hidden="true" />}
                label={smokeBusy ? "Probing…" : "Run smoke"}
                onClick={() => {
                  onRunSmoke();
                  close();
                }}
                disabled={!bot || smokeBusy}
              />
              <MenuItem
                icon={<RefreshCw className="size-3.5" aria-hidden="true" />}
                label="Refresh"
                onClick={() => {
                  onRefresh();
                  close();
                }}
              />

              <div className="my-1 border-t border-border/60" role="separator" />

              {confirmingArchive ? (
                <div className="space-y-1 px-1 py-1">
                  <p className="text-xs text-muted-foreground">
                    Archive keeps the profile and history. Continue?
                  </p>
                  <div className="flex gap-1">
                    <Button size="sm" variant="secondary" onClick={onConfirmArchive} loading={archiveBusy}>
                      {archiveBusy ? "Archiving…" : "Confirm archive"}
                    </Button>
                    <Button size="sm" variant="ghost" onClick={onCancelArchive} disabled={archiveBusy}>
                      Keep
                    </Button>
                  </div>
                </div>
              ) : (
                <MenuItem
                  icon={<Archive className="size-3.5" aria-hidden="true" />}
                  label="Archive…"
                  onClick={onRequestArchive}
                  disabled={!bot || archiveBusy}
                />
              )}

              {confirmingDelete ? (
                <div className="space-y-1 px-1 py-1">
                  <p className="text-xs text-destructive">
                    Delete removes the bot, its model config and routines permanently.
                  </p>
                  <div className="flex gap-1">
                    <Button size="sm" variant="danger" onClick={onConfirmDelete} loading={deleteBusy}>
                      {deleteBusy ? "Deleting…" : "Confirm delete"}
                    </Button>
                    <Button size="sm" variant="ghost" onClick={onCancelDelete} disabled={deleteBusy}>
                      Keep
                    </Button>
                  </div>
                </div>
              ) : (
                <MenuItem
                  icon={<Trash2 className="size-3.5" aria-hidden="true" />}
                  label="Delete…"
                  onClick={onRequestDelete}
                  disabled={!bot}
                  destructive
                />
              )}
            </div>
          )}
        </div>
      </div>
    </header>
  );
}
