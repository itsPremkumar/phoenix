"use client";

import { Building2, Loader2 } from "lucide-react";
import { useEffect, useState } from "react";
import { CompanyOptionItems } from "@/components/common/EntityOptionItems";
import { FolderPicker } from "@/components/common/FolderPicker";
import { Btn, ErrorBox, Field, inputCls } from "@/components/ui";
import { type CompanySummary, listCompanies } from "@/lib/company";
import { errMsg } from "@/lib/http";
import { createProject, type Project } from "@/lib/projects";

/**
 * Create a project under the selected bot.
 *
 * The write is the real one: `POST /projects` with the selected bot attached as
 * `lead` through `createProject(name, instructions, agents)`, which is the same
 * path `BotProfileCard`'s Project button already uses. A project that is meant
 * to belong to a bot and then does not is the failure this avoids, so the bot is
 * attached by default and the checkbox says so rather than hiding it.
 *
 * Success is reported from the server's own response — the `Project` object the
 * route returned — and never from the name the user typed. A 2xx is not proof
 * the bot joined, so the confirmed project is what is handed back and the
 * caller re-reads the project list.
 */
export function NewProjectDialog(props: {
  /** The bot this project belongs to, or `null` for an unattached project. */
  botName: string | null;
  botDisplayName: string | null;
  onClose: () => void;
  onCreated: (project: Project) => void;
}) {
  const [name, setName] = useState("");
  const [instructions, setInstructions] = useState("");
  const [folder, setFolder] = useState("");
  const [folderPickerOpen, setFolderPickerOpen] = useState(false);
  const [companyId, setCompanyId] = useState("");
  const [companies, setCompanies] = useState<CompanySummary[]>([]);
  const [companyListState, setCompanyListState] = useState<"loading" | "ok" | "error">("loading");
  const [companyListError, setCompanyListError] = useState<string | null>(null);
  const [attachBot, setAttachBot] = useState(true);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);

  // Read the real company portfolio so the operator picks an existing scope
  // instead of typing an id that may not exist. A failed read is shown as a
  // failed read — it never silently becomes "there are no companies".
  useEffect(() => {
    let active = true;
    listCompanies()
      .then((rows) => {
        if (!active) return;
        setCompanies(rows);
        setCompanyListState("ok");
      })
      .catch((err: unknown) => {
        if (!active) return;
        setCompanyListError(errMsg(err));
        setCompanyListState("error");
      });
    return () => {
      active = false;
    };
  }, []);

  const trimmed = name.trim();
  // The server requires a non-empty name of at most 128 characters, so a
  // control that could only fail is disabled instead of offering a 422.
  const canSubmit = trimmed.length > 0 && trimmed.length <= 128 && !saving;

  const submit = async () => {
    if (!canSubmit) return;
    setSaving(true);
    setError(null);
    try {
      const agents = attachBot && props.botName ? [{ name: props.botName, role: "lead" }] : [];
      const project = await createProject(trimmed, instructions.trim(), agents, {
        folder: folder.trim() || null,
        company_id: companyId.trim() || null,
      });
      // The server's own record, not the draft.
      props.onCreated(project);
    } catch (err) {
      setError(`The project was not created. ${errMsg(err)}`);
    } finally {
      setSaving(false);
    }
  };

  return (
    <dialog
      open
      aria-modal="true"
      aria-label="New project"
      className="fixed inset-0 z-50 m-0 flex h-full w-full max-h-none max-w-none items-start justify-center border-0 bg-transparent p-0 pt-24"
    >
      <button
        type="button"
        className="absolute inset-0 bg-black/40"
        aria-label="Close"
        onClick={props.onClose}
      ></button>
      <div className="relative w-full max-w-sm rounded-2xl border border-border bg-card p-4 elev-3 space-y-3">
        <div className="flex items-center gap-2">
          <Building2 className="size-4 text-primary" />
          <h2 className="text-sm font-semibold">New project</h2>
        </div>

        <p className="text-[11px] text-muted-foreground">
          Projects hold conversations, files and tasks for one piece of work.
        </p>

        {error && <ErrorBox message={error} onRetry={() => void submit()} />}

        <Field
          label="Project name"
          hint={
            trimmed.length > 128
              ? "The Gateway accepts at most 128 characters."
              : "Required. Between 1 and 128 characters."
          }
        >
          <input
            value={name}
            onChange={(event) => setName(event.target.value)}
            onKeyDown={(event) => {
              if (event.key === "Enter") void submit();
              if (event.key === "Escape") props.onClose();
            }}
            className={inputCls}
            placeholder="Website Redesign"
            maxLength={160}
          />
        </Field>

        <Field label="Instructions" hint="Optional. Read by every agent that joins the project.">
          <textarea
            value={instructions}
            onChange={(event) => setInstructions(event.target.value)}
            className={`${inputCls} min-h-20 resize-y`}
            placeholder="What this project is for, and what done looks like."
          />
        </Field>

        <div className="grid grid-cols-2 gap-2">
          <Field
            label="Project folder"
            hint="Optional. Browse picks a folder inside your workspace roots."
          >
            <div className="flex gap-2">
              <input
                value={folder}
                onChange={(event) => setFolder(event.target.value)}
                className={inputCls}
                placeholder="C:\work\my-project"
                aria-label="Project folder"
              />
              <Btn variant="ghost" onClick={() => setFolderPickerOpen(true)}>
                Browse…
              </Btn>
            </div>
            {folderPickerOpen && (
              <FolderPicker
                open
                startPath={folder || null}
                onClose={() => setFolderPickerOpen(false)}
                onPick={(path) => {
                  setFolder(path);
                  setFolderPickerOpen(false);
                }}
              />
            )}
          </Field>
          <Field
            label="Company"
            hint={
              companyListState === "loading"
                ? "Loading the company list…"
                : companyListState === "error"
                  ? `Company list unavailable: ${companyListError ?? "unknown error"}. You can still create a standalone project.`
                  : companies.length === 0
                    ? "No companies yet. Leave empty for a standalone project."
                    : "Optional company scope. Leave empty for a standalone project."
            }
          >
            <select
              value={companyId}
              onChange={(event) => setCompanyId(event.target.value)}
              className={inputCls}
              disabled={companyListState !== "ok"}
              aria-label="Company"
            >
              <option value="">No company (standalone)</option>
              {companyListState === "ok" && <CompanyOptionItems companies={companies} />}
              {/* Keep a selection that is no longer in the list visible instead
                  of silently dropping it from the control. */}
              {companyId && !companies.some((c) => c.company_id === companyId) && (
                <option value={companyId}>{companyId} (not in list)</option>
              )}
            </select>
          </Field>
        </div>

        {props.botName && (
          <label className="flex items-start gap-2 text-[11px]">
            <input
              type="checkbox"
              checked={attachBot}
              onChange={(event) => setAttachBot(event.target.checked)}
              className="mt-0.5"
            />
            <span>
              Attach <strong>{props.botDisplayName || props.botName}</strong> as the project lead.
              <span className="block text-[11px] text-muted-foreground">
                Sent as part of the create request, so the bot is a member from the moment the
                project exists.
              </span>
            </span>
          </label>
        )}

        <div className="flex items-center justify-end gap-2 pt-1">
          <Btn variant="ghost" onClick={props.onClose}>
            Cancel
          </Btn>
          <Btn onClick={() => void submit()} disabled={!canSubmit}>
            {saving ? (
              <Loader2 className="size-3.5 animate-spin" />
            ) : (
              <Building2 className="size-3.5" />
            )}
            {saving ? "Creating…" : "Create project"}
          </Btn>
        </div>
      </div>
    </dialog>
  );
}
