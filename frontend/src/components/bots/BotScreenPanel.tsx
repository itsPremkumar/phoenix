"use client";

import { useCallback, useEffect, useState } from "react";
import { Hand, Monitor, Play, RefreshCw } from "lucide-react";

import { Btn } from "@/components/ui";
import { apiFetch } from "@/lib/api-client";
import { errMsg } from "@/lib/http";
import { Notice } from "./detail-primitives";

interface BotScreenStatus {
  bot_id: string;
  bot_name: string;
  bot_state: string;
  takeover_active: boolean;
  takeover_by: string | null;
  takeover_at: string | null;
  active_thread_id: string | null;
  stream_url: string | null;
}

/**
 * Per-bot visual screen & human-in-the-loop takeover panel.
 *
 * Connects to `GET /api/bots/{name}/screen`, `POST /api/bots/{name}/screen/takeover`,
 * and `POST /api/bots/{name}/screen/handback`. Fails independently from the rest
 * of the Bot Detail page.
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
    return (await res.json()) as BotScreenStatus;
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
                <span className={status.takeover_active ? "text-agent-status-attention" : "text-muted-foreground"}>
                  {status.takeover_active ? "Human Takeover Active (Bot Paused)" : "No Human Takeover"}
                </span>
              </div>
              <div className="text-xs text-muted-foreground">
                Bot-reported state:{" "}
                <span className="font-mono">
                  {status.bot_state?.trim() ? status.bot_state : "not reported"}
                </span>
                {status.takeover_active
                  ? ""
                  : " (autonomy is the bot's own state, not inferred from takeover being off)"}
              </div>
              <div className="text-xs text-muted-foreground">
                {status.active_thread_id
                  ? `Active thread: ${status.active_thread_id}`
                  : "No active browser thread reported yet."}
              </div>
            </div>

            <div className="flex items-center gap-2">
              {status.takeover_active ? (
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
