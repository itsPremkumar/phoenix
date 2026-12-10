import { Archive, ArrowUpRight, FlaskConical, PencilLine, RefreshCw, Trash2 } from "lucide-react";
import type { ReactNode } from "react";

import { Button } from "@/components/primitives/Button";
import { botFaceDataUrl } from "@/lib/bot-face";
import { botDisplayName, type BotProfile } from "@/types/bots";

import { BotStatusBadge } from "../detail-primitives";

/** A quiet chip for facts that have no status vocabulary of their own. */
const CHIP =
  "inline-flex items-center rounded-full border border-border/60 bg-muted/40 px-2 py-0.5 text-[11px] font-medium text-muted-foreground";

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
        <h1 className="text-3xl font-semibold tracking-tight">{bot ? botDisplayName(bot) : name}</h1>
        <p className="mt-0.5 font-mono text-xs text-muted-foreground">{name}</p>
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
        <Button
          size="sm"
          variant="secondary"
          onClick={onRunSmoke}
          disabled={!bot || smokeBusy}
          loading={smokeBusy}
          title={
            bot
              ? "Run one real bot-scoped run and record the observed result"
              : "The profile could not be read, so there is nothing to probe"
          }
        >
          {!smokeBusy && <FlaskConical className="size-3.5" aria-hidden="true" />}
          {smokeBusy ? "Probing…" : "Run smoke"}
        </Button>
        <Button size="sm" variant="ghost" onClick={onRefresh}>
          <RefreshCw className="size-3.5" aria-hidden="true" /> Refresh
        </Button>
        {confirmingArchive ? (
          <span className="flex items-center gap-1.5">
            <Button
              size="sm"
              variant="secondary"
              onClick={onConfirmArchive}
              loading={archiveBusy}
              title="Archive this bot: keep the profile and its history instead of deleting it"
            >
              <Archive className="size-3.5" aria-hidden="true" />
              {archiveBusy ? "Archiving…" : "Confirm archive"}
            </Button>
            <Button size="sm" variant="ghost" onClick={onCancelArchive} disabled={archiveBusy}>
              Keep
            </Button>
          </span>
        ) : (
          <Button
            size="sm"
            variant="secondary"
            onClick={onRequestArchive}
            disabled={!bot || archiveBusy}
            title={
              bot
                ? "Archive this bot: keep the profile for history (delete removes it)"
                : "The profile could not be read, so there is nothing to archive"
            }
          >
            <Archive className="size-3.5" aria-hidden="true" /> Archive
          </Button>
        )}
        {confirmingDelete ? (
          <span className="flex items-center gap-1.5">
            <Button
              size="sm"
              variant="danger"
              onClick={onConfirmDelete}
              loading={deleteBusy}
              title="Delete this bot, its model config, and its routines permanently"
            >
              <Trash2 className="size-3.5" aria-hidden="true" />
              {deleteBusy ? "Deleting…" : "Confirm delete"}
            </Button>
            <Button size="sm" variant="secondary" onClick={onCancelDelete} disabled={deleteBusy}>
              Keep
            </Button>
          </span>
        ) : (
          <Button
            size="sm"
            variant="secondary"
            className="text-destructive hover:text-destructive"
            onClick={onRequestDelete}
            disabled={!bot}
            title={bot ? "Delete this bot permanently" : "The profile could not be read, so there is nothing to delete"}
          >
            <Trash2 className="size-3.5" aria-hidden="true" /> Delete
          </Button>
        )}
      </div>
    </header>
  );
}
