"use client";

import { useCallback, useEffect, useState } from "react";
import { Hand, Monitor, Play, RefreshCw } from "lucide-react";

import { Btn } from "@/components/ui";
import { apiFetch } from "@/lib/api-client";
import { normalizeBotScreenStatus, type BotScreenStatus } from "@/lib/bot-screen";
import { errMsg } from "@/lib/http";
import { Notice } from "./detail-primitives";

/**
 * Per-bot visual screen & human-in-the-loop takeover panel.
 *
 * Connects to `GET /api/bots/{name}/screen`, `POST /api/bots/{name}/screen/takeover`,
 * and `POST /api/bots/{name}/screen/handback`. Fails independently from the rest
 * of the Bot Detail page.
 *
 * The answer is normalized (`lib/bot-screen.ts`), never cast: a field the
 * Gateway did not report stays absent, and an unreported takeover state offers
 * neither action rather than assuming the bot is free.
 */
export function BotScreenPanel({ name }: { name: string }) {
  const [status, setStatus] = useState<BotScreenStatus | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);
  const [busy, setBusy] = useState(false);

  const readStatus = useCallback(async () => {
    const res = await apiFetch(`/api/bots/${encodeURIComponent(name)}/screen`);
    if (!res.ok) {
      throw new Error(`HTTP ${res.status}`);
    }
    return normalizeBotScreenStatus(await res.json());
  }, [name]);

  const land = useCallback((data: BotScreenStatus) => setStatus(data), []);
  const fail = useCallback((err: unknown) => setError(errMsg(err)), []);

  const load = useCallback(async () => {
    setLoading(true);
    setError(null);
    try {
      land(await readStatus());
    } catch (err) {
      fail(err);
    } finally {
      setLoading(false);
    }
  }, [readStatus, land, fail]);

  useEffect(() => {
    let live = true;
    readStatus().then(
      (data) => {
        if (!live) return;
        land(data);
        setLoading(false);
      },
      (err: unknown) => {
        if (!live) return;
        fail(err);
        setLoading(false);
      },
    );
    return () => {
      live = false;
    };
  }, [readStatus, land, fail]);

  const toggleTakeover = async (takeover: boolean) => {
    setBusy(true);
    setError(null);
    try {
      const action = takeover ? "takeover" : "handback";
      const res = await apiFetch(
        `/api/bots/${encodeURIComponent(name)}/screen/${action}`,
        { method: "POST" },
      );
      if (!res.ok) {
        throw new Error(`HTTP ${res.status}`);
      }
      await load();
    } catch (err) {
      setError(errMsg(err));
    } finally {
      setBusy(false);
    }
  };

  const takeover = status?.takeover_active ?? null;

  return (
    <section className="rounded-lg border border-border bg-card p-4 space-y-3">
      <div className="flex flex-wrap items-start justify-between gap-2">
        <div className="flex items-start gap-2">
          <Monitor className="mt-0.5 size-4 text-muted-foreground" />
          <div>
            <h2 className="text-sm font-medium text-foreground">Bot Screen &amp; Takeover</h2>
            <p className="text-xs text-muted-foreground">
              Live browser/workspace stream for this bot with pause-and-takeover for 2FA or login prompts.
            </p>
          </div>
        </div>
        <Btn variant="ghost" onClick={() => void load()} disabled={loading || busy}>
          <RefreshCw className={`size-3.5 ${loading ? "animate-spin" : ""}`} />
          Refresh
        </Btn>
      </div>

      {error && <Notice tone="bad">{error}</Notice>}

      {!error && loading && !status && (
        <p className="text-xs text-muted-foreground">Loading bot screen state…</p>
      )}

      {status && (
        <div className="space-y-3 text-xs">
          <div className="flex flex-wrap items-center justify-between gap-2 rounded-md border border-border/60 bg-background/40 px-3 py-2">
            <div className="space-y-0.5">
              <div className="font-medium text-foreground">
                Control:{" "}
                <span className={takeover === true ? "text-agent-status-attention" : "text-muted-foreground"}>
                  {takeover === true
                    ? "Human Takeover Active (Bot Paused)"
                    : takeover === false
                      ? "No Human Takeover"
                      : "Takeover state not reported"}
                </span>
              </div>
              <div className="text-xs text-muted-foreground">
                Bot-reported state:{" "}
                <span className="font-mono">
                  {status.bot_state?.trim() ? status.bot_state : "not reported"}
                </span>
                {takeover === false
                  ? " (autonomy is the bot's own state, not inferred from takeover being off)"
                  : takeover === null
                    ? " (whether a human holds the screen was not reported)"
                    : ""}
              </div>
              <div className="text-xs text-muted-foreground">
                {status.active_thread_id
                  ? `Active thread: ${status.active_thread_id}`
                  : "No active browser thread reported yet."}
              </div>
            </div>

            <div className="flex items-center gap-2">
              {takeover === null ? (
                <Btn
                  variant="ghost"
                  disabled
                  title="The Gateway did not report whether a human holds the screen, so neither action can be offered."
                >
                  Takeover controls unavailable
                </Btn>
              ) : takeover ? (
                <Btn
                  variant="primary"
                  onClick={() => void toggleTakeover(false)}
                  disabled={busy}
                >
                  <Play className="size-3.5" />
                  Hand Back to Bot
                </Btn>
              ) : (
                <Btn
                  variant="ghost"
                  onClick={() => void toggleTakeover(true)}
                  disabled={busy}
                >
                  <Hand className="size-3.5" />
                  Take Over Screen
                </Btn>
              )}
            </div>
          </div>

          {status.takeover_by !== null && (
            <p className="text-xs text-muted-foreground">
              Held by <span className="font-mono">{status.takeover_by}</span>
              {status.takeover_at !== null ? ` since ${status.takeover_at}` : " (time not reported)"}
            </p>
          )}

          {status.stream_url && (
            <div className="rounded-md border border-border/60 bg-muted/20 px-3 py-2 text-xs text-muted-foreground">
              Stream endpoint: <code className="text-foreground">{status.stream_url}</code>
            </div>
          )}
        </div>
      )}
    </section>
  );
}
