"use client";

/**
 * Per-bot tools, skills and the skills hub.
 *
 * Reads and writes `GET/PUT /api/bots/{name}/settings/tools` through
 * `lib/bot-tools-settings.ts`. The available catalogues are injected by the
 * caller (`availableToolsets` / `availableSkills`) because this panel does not
 * own the roster or the skill catalogue reads.
 *
 * Honesty rules this panel renders:
 *
 *  - A list the Gateway did not report reads "not reported" and every row is
 *    shown unchecked with that word beside it. It is never rendered as
 *    "disabled" (a claim) or "enabled" (an assumption).
 *  - A stored name the available catalogue no longer lists is still shown, so
 *    a shrinking catalogue cannot silently hide an enabled toolset.
 *  - Nothing is saved unless the draft actually differs from the server's
 *    list; the save sends the current lists (a replacement), never a partial
 *    guess.
 *  - The skills hub installs through the repo's real `POST /skills/install`
 *    route. Where no installer is wired it renders a disabled state naming the
 *    missing capability, and it never announces an install the server did not
 *    answer.
 */

import { useCallback, useEffect, useState } from "react";
import { AlertTriangle, Check, Download, Loader2, RefreshCw, Search } from "lucide-react";

import { Btn, inputCls } from "@/components/ui";
import { errMsg } from "@/lib/http";
import { type AsyncRead, settleRead } from "@/lib/use-async-read";
import {
  fetchToolsSettings,
  installAvailability,
  mergeNames,
  reportedState,
  saveToolsSettings,
  selectionDiff,
  toggleSelection,
  type ToolsSettings,
} from "@/lib/bot-tools-settings";
import { installSkill as defaultInstallSkill } from "@/lib/skills";

type Phase =
  | { kind: "loading" }
  | { kind: "error"; reason: string }
  | { kind: "ready"; settings: ToolsSettings };

export interface ToolsSkillsPanelProps {
  /** Bot name, path-encoded by the client. */
  name: string;
  /** Toolsets the Gateway offers this bot, from its catalogue. */
  availableToolsets: string[];
  /** Skills the Gateway offers this bot, from its catalogue. */
  availableSkills: string[];
  /**
   * Install one skill into this installation. Defaults to the repo's
   * `installSkill` (`POST /skills/install`). Pass `null` where that route does
   * not exist: the hub then renders a disabled state naming the missing
   * capability instead of pretending to install.
   */
  onInstallSkill?: ((name: string) => Promise<string>) | null;
}

export function ToolsSkillsPanel({
  name,
  availableToolsets,
  availableSkills,
  onInstallSkill,
}: ToolsSkillsPanelProps) {
  const [phase, setPhase] = useState<Phase>({ kind: "loading" });
  const [draftToolsets, setDraftToolsets] = useState<string[] | null>(null);
  const [draftSkills, setDraftSkills] = useState<string[] | null>(null);
  const [search, setSearch] = useState("");
  const [tab, setTab] = useState<"lists" | "hub">("lists");
  const [hubSearch, setHubSearch] = useState("");
  const [installing, setInstalling] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const [actionError, setActionError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);

  const land = useCallback((read: AsyncRead<ToolsSettings>) => {
    if (read.state === "ok") setPhase({ kind: "ready", settings: read.value });
    else if (read.state === "error") setPhase({ kind: "error", reason: read.reason });
  }, []);

  // Action-driven re-read: the loading resets belong to the event that asks
  // for them, not to the mount effect (whose initial state is already loading).
  const reload = useCallback(async () => {
    setPhase({ kind: "loading" });
    setActionError(null);
    setNotice(null);
    setDraftToolsets(null);
    setDraftSkills(null);
    await settleRead(() => fetchToolsSettings(name), () => false, land);
  }, [name, land]);

  useEffect(() => {
    let live = true;
    void settleRead(() => fetchToolsSettings(name), () => !live, land);
    return () => {
      live = false;
    };
  }, [name, land]);

  // The repo's install route exists (lib/skills.ts); a caller without one
  // passes null and gets the honest disabled state below.
  const installer = onInstallSkill === undefined ? defaultInstallSkill : onInstallSkill;
  const install = installAvailability(installer);

  const query = search.trim().toLowerCase();
  const matches = (value: string) => !query || value.toLowerCase().includes(query);
  const hubQuery = hubSearch.trim().toLowerCase();
  const hubSkills = availableSkills.filter((skill) => !hubQuery || skill.toLowerCase().includes(hubQuery));

  if (phase.kind === "loading") {
    return (
      <output className="block rounded-xl border border-border/60 bg-card/40 p-4" data-panel="tools-skills">
        <h2 className="mb-2 text-xs font-semibold uppercase tracking-wide text-muted-foreground">Tools &amp; skills</h2>
        <p className="text-sm text-muted-foreground">Loading the tools and skills settings…</p>
      </output>
    );
  }

  if (phase.kind === "error") {
    return (
      <section
        className="rounded-xl border border-destructive/40 bg-destructive/5 p-4"
        role="alert"
        data-panel="tools-skills"
      >
        <h2 className="mb-2 text-xs font-semibold uppercase tracking-wide text-muted-foreground">Tools &amp; skills</h2>
        <p className="flex items-start gap-2 text-sm text-destructive">
          <AlertTriangle className="mt-0.5 size-3.5 shrink-0" />
          <span>
            <span className="font-medium">Could not load the tools and skills settings.</span> The gateway said:{" "}
            <span className="font-mono text-xs">{phase.reason}</span>
          </span>
        </p>
        <Btn variant="ghost" className="mt-3" onClick={() => void reload()}>
          <RefreshCw className="size-3" /> Retry
        </Btn>
      </section>
    );
  }

  const settings = phase.settings;
  const baseline = settings.value;
  const selectedToolsets = draftToolsets ?? baseline.enabled_toolsets;
  const selectedSkills = draftSkills ?? baseline.enabled_tools;
  const dirty =
    selectionDiff(baseline.enabled_toolsets, selectedToolsets).changed ||
    selectionDiff(baseline.enabled_tools, selectedSkills).changed;

  const edit = (update: () => void) => {
    // Editing starts a new intent: the last action's message no longer
    // describes this draft.
    setNotice(null);
    setActionError(null);
    update();
  };

  const save = async () => {
    if (saving || !dirty) return;
    setSaving(true);
    setActionError(null);
    setNotice(null);
    try {
      const saved = await saveToolsSettings(
        name,
        { enabled_toolsets: selectedToolsets, enabled_tools: selectedSkills },
        settings.version,
      );
      setDraftToolsets(null);
      setDraftSkills(null);
      // A PUT answer that omitted a list we just wrote is not evidence the
      // list is gone: re-read rather than render "not reported" over a save.
      const lostLists =
        (selectedToolsets !== null && saved.value.enabled_toolsets === null) ||
        (selectedSkills !== null && saved.value.enabled_tools === null);
      const next = lostLists ? await fetchToolsSettings(name) : saved;
      setPhase({ kind: "ready", settings: next });
      setNotice("Saved. The Gateway's stored answer is shown above.");
    } catch (err) {
      setActionError(errMsg(err));
    } finally {
      setSaving(false);
    }
  };

  const runInstall = async (skill: string) => {
    if (!install.available || typeof installer !== "function" || installing !== null) return;
    setInstalling(skill);
    setActionError(null);
    setNotice(null);
    try {
      // The message is the server's own answer; nothing here claims success.
      setNotice(await installer(skill));
    } catch (err) {
      setActionError(errMsg(err));
    } finally {
      setInstalling(null);
    }
  };

  return (
    <section className="space-y-4 rounded-xl border border-border/60 bg-card/40 p-4" data-panel="tools-skills">
      <header className="flex flex-wrap items-start justify-between gap-2">
        <div>
          <h2 className="text-xs font-semibold uppercase tracking-wide text-muted-foreground">Tools &amp; skills</h2>
          <p className="mt-0.5 text-xs text-muted-foreground">
            What this bot may use. The Gateway&apos;s stored selection is the only source of truth; a list it did not
            report is not an empty one.
          </p>
        </div>
        <Btn variant="ghost" onClick={() => void reload()} disabled={saving}>
          <RefreshCw className="size-3" /> Refresh
        </Btn>
      </header>

      <div className="flex gap-1.5" role="tablist" aria-label="Tools and skills views">
        <TabButton active={tab === "lists"} onClick={() => setTab("lists")}>
          Tools &amp; skills
        </TabButton>
        <TabButton active={tab === "hub"} onClick={() => setTab("hub")}>
          Skills hub
        </TabButton>
      </div>

      {tab === "lists" ? (
        <div className="space-y-4" data-subview="tools-skills-lists">
          <div className="relative">
            <Search className="absolute left-2.5 top-1/2 size-3.5 -translate-y-1/2 text-muted-foreground" />
            <input
              value={search}
              onChange={(e) => setSearch(e.target.value)}
              placeholder="Search toolsets and skills…"
              className={`${inputCls} pl-8`}
              aria-label="Search toolsets and skills"
            />
          </div>

          <NameList
            title="Toolsets"
            available={availableToolsets}
            reported={baseline.enabled_toolsets}
            selected={selectedToolsets}
            disabled={saving}
            matches={matches}
            onToggle={(item, on) =>
              edit(() => setDraftToolsets(toggleSelection(selectedToolsets, item, on)))
            }
          />
          <NameList
            title="Skills"
            available={availableSkills}
            reported={baseline.enabled_tools}
            selected={selectedSkills}
            disabled={saving}
            matches={matches}
            onToggle={(item, on) => edit(() => setDraftSkills(toggleSelection(selectedSkills, item, on)))}
          />

          <div className="flex flex-wrap items-center gap-2 border-t border-border/50 pt-3">
            <Btn onClick={() => void save()} disabled={!dirty || saving}>
              {saving ? <Loader2 className="size-3.5 animate-spin" /> : <Check className="size-3.5" />}
              {saving ? "Saving" : "Save changes"}
            </Btn>
            <span className="text-xs text-muted-foreground">
              {dirty ? "Your changes replace the stored selection." : "No changes to save."}
            </span>
          </div>

          <p className="text-xs text-muted-foreground">
            Version {settings.version ?? "not reported"} · updated {settings.updated_at ?? "not reported"}
          </p>
        </div>
      ) : (
        <div className="space-y-2" data-subview="skills-hub">
          <p className="text-xs text-muted-foreground">
            Browse the skills this installation offers. Installing is a server action; the message after it is the
            Gateway&apos;s own answer.
          </p>

          {!install.available && (
            <output className="flex items-start gap-2 rounded-lg border border-agent-status-attention/40 bg-agent-status-attention/10 px-3 py-2 text-xs text-agent-status-attention">
              <AlertTriangle className="mt-0.5 size-3.5 shrink-0" />
              <span>
                <span className="font-medium">Installing skills is unavailable.</span> {install.reason} Nothing will be
                installed.
              </span>
            </output>
          )}

          <div className="relative">
            <Search className="absolute left-2.5 top-1/2 size-3.5 -translate-y-1/2 text-muted-foreground" />
            <input
              value={hubSearch}
              onChange={(e) => setHubSearch(e.target.value)}
              placeholder="Search the skills hub…"
              className={`${inputCls} pl-8`}
              aria-label="Search the skills hub"
            />
          </div>

          {availableSkills.length === 0 ? (
            <p className="text-xs italic text-muted-foreground">No skills were offered to browse.</p>
          ) : hubSkills.length === 0 ? (
            <p className="text-xs italic text-muted-foreground">Nothing matches “{hubSearch.trim()}”.</p>
          ) : (
            <ul className="space-y-1">
              {hubSkills.map((skill) => (
                <li
                  key={skill}
                  className="flex items-center gap-2 rounded-lg border border-border/50 px-2.5 py-1.5"
                >
                  <span className="min-w-0 flex-1 truncate font-mono text-xs">{skill}</span>
                  <Btn
                    variant="ghost"
                    disabled={!install.available || installing !== null}
                    title={install.available ? undefined : install.reason ?? undefined}
                    onClick={() => void runInstall(skill)}
                  >
                    {installing === skill ? (
                      <Loader2 className="size-3.5 animate-spin" />
                    ) : (
                      <Download className="size-3.5" />
                    )}
                    {installing === skill ? "Installing" : "Install"}
                  </Btn>
                </li>
              ))}
            </ul>
          )}
        </div>
      )}

      {actionError && (
        <div
          className="rounded-lg border border-destructive/40 bg-destructive/5 p-2.5 text-xs text-destructive"
          role="alert"
        >
          {actionError}
        </div>
      )}
      {notice && (
        <output className="block rounded-lg border border-border/60 bg-muted/30 p-2.5 text-xs text-muted-foreground">
          {notice}
        </output>
      )}
    </section>
  );
}

/** One catalogue list with per-name switches, honest about an unreported baseline. */
function NameList({
  title,
  available,
  reported,
  selected,
  disabled,
  matches,
  onToggle,
}: {
  title: string;
  available: string[];
  /** The server's list, or `null` when it did not report one. */
  reported: string[] | null;
  /** The draft (or the reported list when untouched). */
  selected: string[] | null;
  disabled: boolean;
  matches: (value: string) => boolean;
  onToggle: (name: string, enabled: boolean) => void;
}) {
  const names = mergeNames(available, reported);
  const filtered = names.filter(matches);
  const noun = title.toLowerCase();

  return (
    <div data-list={noun}>
      <div className="flex items-center justify-between gap-2">
        <p className="text-xs font-medium">{title}</p>
        <span className="text-xs text-muted-foreground">
          {reported === null ? "not reported" : `${reported.length} enabled`}
        </span>
      </div>

      {reported === null && (
        <p className="mt-1 text-xs text-muted-foreground">
          The Gateway did not report the enabled {noun} for this bot. Nothing is shown as enabled.
        </p>
      )}

      {names.length === 0 ? (
        <p className="mt-1 text-xs italic text-muted-foreground">No {noun} were offered for this bot.</p>
      ) : filtered.length === 0 ? (
        <p className="mt-1 text-xs italic text-muted-foreground">Nothing matches the search.</p>
      ) : (
        <ul className="mt-1.5 space-y-1">
          {filtered.map((item) => {
            const state = reportedState(reported, item);
            const checked = selected?.includes(item) ?? false;
            return (
              <li
                key={item}
                className="flex items-center gap-2 rounded-lg border border-border/50 px-2.5 py-1.5"
              >
                <button
                  type="button"
                  role="switch"
                  aria-checked={checked}
                  aria-label={`${checked ? "Disable" : "Enable"} ${item}`}
                  disabled={disabled}
                  onClick={() => onToggle(item, !checked)}
                  className={`relative h-5 w-9 shrink-0 rounded-full transition-colors ${
                    checked ? "bg-primary" : "bg-muted"
                  } disabled:opacity-40`}
                >
                  <span
                    className={`absolute top-0.5 size-4 rounded-full bg-white shadow transition-all ${
                      checked ? "left-[18px]" : "left-0.5"
                    }`}
                  />
                </button>
                <span className="min-w-0 flex-1 truncate font-mono text-xs">{item}</span>
                <span
                  className={`shrink-0 rounded-full border px-1.5 py-0.5 text-xs ${
                    state === "enabled"
                      ? "border-agent-status-online/40 bg-agent-status-online/10 text-agent-status-online"
                      : state === "disabled"
                        ? "border-border/60 bg-muted/30 text-muted-foreground"
                        : "border-agent-status-attention/40 bg-agent-status-attention/10 text-agent-status-attention"
                  }`}
                >
                  {state}
                </span>
              </li>
            );
          })}
        </ul>
      )}
    </div>
  );
}

function TabButton({
  active,
  onClick,
  children,
}: {
  active: boolean;
  onClick: () => void;
  children: React.ReactNode;
}) {
  return (
    <button
      type="button"
      role="tab"
      aria-selected={active}
      onClick={onClick}
      className={`rounded-lg border px-2.5 py-1 text-xs transition-colors ${
        active
          ? "border-primary/40 bg-primary/10 text-foreground"
          : "border-border/60 text-muted-foreground hover:bg-muted/40"
      }`}
    >
      {children}
    </button>
  );
}
