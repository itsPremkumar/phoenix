"use client";

import { useCallback, useEffect, useState } from "react";
import {
  listUploads,
  uploadFiles,
  deleteUpload,
  artifactUrl,
  previewArtifact,
  type UploadedFile,
} from "@/lib/files";
import {
  EmptyState,
  ErrorBox,
  Btn,
  Modal,
  SkeletonList,
} from "@/components/ui";
import {
  PageHeader,
  SettingsCard,
  SettingsRow,
  StateBoundary,
} from "@/components/patterns";
import { errMsg } from "@/lib/http";
import { ConfirmDialog } from "@/components/primitives/overlays/ConfirmDialog";
import { Upload, Trash2, Download, Eye, RefreshCw } from "lucide-react";

function fmtSize(n: number): string {
  if (!n) return "—";
  if (n < 1024) return `${n} B`;
  if (n < 1024 * 1024) return `${(n / 1024).toFixed(1)} KB`;
  return `${(n / 1024 / 1024).toFixed(1)} MB`;
}

/** The shared look of a file row's icon actions; the tone is set per action. */
const ROW_ACTION =
  "rounded-lg p-1.5 text-agent-ink-tertiary transition-colors hover:bg-agent-surface-raised focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-agent-line-focus";
const ROW_ACTION_NEUTRAL = `${ROW_ACTION} hover:text-agent-ink-primary`;
const ROW_ACTION_DELETE = `${ROW_ACTION} hover:text-agent-status-error`;

export function FilesSection(props: { threadId: string | null }) {
  const [files, setFiles] = useState<UploadedFile[]>([]);
  const [loading, setLoading] = useState(false);
  /** The upload list read's own failure; the list card retries it. */
  const [listError, setListError] = useState<string | null>(null);
  /** A failed upload, preview or delete; the list itself may still be fine. */
  const [actionError, setActionError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [uploading, setUploading] = useState(false);
  const [preview, setPreview] = useState<{ name: string; text: string } | null>(
    null,
  );
  /** The file staged for deletion; the ConfirmDialog owns the decision. */
  const [pendingDelete, setPendingDelete] = useState<string | null>(null);

  const load = useCallback(async () => {
    if (!props.threadId) return;
    setLoading(true);
    setListError(null);
    setActionError(null);
    try {
      setFiles(await listUploads(props.threadId));
    } catch (e) {
      setListError(errMsg(e));
    } finally {
      setLoading(false);
    }
  }, [props.threadId]);

  // A different thread has a different file list: reset the preview during
  // render (React's derived-state pattern) rather than from the read effect.
  const [loadedThreadId, setLoadedThreadId] = useState(props.threadId);
  if (props.threadId !== loadedThreadId) {
    setLoadedThreadId(props.threadId);
    setPreview(null);
  }

  useEffect(() => {
    // External read: the loader updates state only after the API answers.
    void (async () => {
      await load();
    })();
  }, [load]);

  const onPick = async (e: React.ChangeEvent<HTMLInputElement>) => {
    if (!props.threadId || !e.target.files || e.target.files.length === 0)
      return;
    setUploading(true);
    setActionError(null);
    try {
      const added = await uploadFiles(props.threadId, e.target.files);
      setFiles((prev) => [...added, ...prev]);
      setNotice(
        `${added.length} file(s) uploaded. The agent can now read them.`,
      );
    } catch (err) {
      setActionError(err instanceof Error ? err.message : "Upload failed.");
    } finally {
      setUploading(false);
      e.target.value = "";
    }
  };

  const onDelete = async (name: string) => {
    if (!props.threadId) return;
    setActionError(null);
    try {
      await deleteUpload(props.threadId, name);
      setFiles((prev) => prev.filter((f) => f.name !== name));
    } catch (e) {
      setActionError(errMsg(e));
    }
  };

  const onPreview = async (name: string) => {
    if (!props.threadId) return;
    setActionError(null);
    try {
      const text = await previewArtifact(props.threadId, `outputs/${name}`);
      setPreview({ name, text });
    } catch {
      // Files the agent created live under outputs/; uploads do not.
      try {
        const text = await previewArtifact(props.threadId, name);
        setPreview({ name, text });
      } catch (e) {
        setActionError(errMsg(e));
      }
    }
  };

  return (
    <div className="workspace-section flex-1 min-h-0 overflow-y-auto w-full">
      <div className="mx-auto max-w-6xl space-y-4 px-4 py-5 sm:px-6">
        <PageHeader
          title="Files"
          description="Upload documents for the agent to read (PDF, Word, Excel, slides are converted automatically), and preview or download files it creates."
          actions={
            <>
              <Btn
                variant="ghost"
                onClick={() => void load()}
                disabled={!props.threadId || loading}
              >
                <RefreshCw className="size-3.5" /> Refresh
              </Btn>
              <label className="inline-flex items-center gap-1.5 px-3 py-2 rounded-xl text-xs font-semibold bg-primary text-primary-foreground hover:opacity-95 cursor-pointer">
                <Upload className="size-3.5" />{" "}
                {uploading ? "Uploading…" : "Upload files"}
                <input
                  type="file"
                  multiple
                  className="hidden"
                  onChange={(e) => void onPick(e)}
                  disabled={!props.threadId || uploading}
                />
              </label>
            </>
          }
        />

        {notice && <p className="text-xs text-agent-status-online">{notice}</p>}
        {actionError && <ErrorBox message={actionError} onRetry={() => void load()} />}

        {!props.threadId ? (
          <EmptyState
            title="No conversation selected"
            hint="Pick or start a chat first — uploads belong to a conversation."
          />
        ) : (
          <SettingsCard
            title="Uploaded files"
            description="Everything this conversation sent to the agent, with the size and type the Gateway reported."
          >
            <div className="py-3 break-words">
              <StateBoundary
                loading={loading}
                error={listError}
                onRetry={() => void load()}
                empty={files.length === 0}
                emptyState={
                  <EmptyState
                    title="No files yet"
                    hint="Upload a file above, or attach one straight from the chat composer. Supported: PDF, Word, Excel, PowerPoint, text and more."
                  />
                }
                skeleton={<SkeletonList rows={4} />}
              >
                <div className="divide-y divide-agent-line-subtle">
                  {files.map((f) => (
                    <SettingsRow
                      key={f.name}
                      label={f.name}
                      description={`${fmtSize(f.size)}${
                        f.type ? ` • ${f.type}` : ""
                      }`}
                    >
                      <div className="flex items-center gap-1">
                        <button
                          type="button"
                          onClick={() => void onPreview(f.name)}
                          className={ROW_ACTION_NEUTRAL}
                          aria-label={`Preview ${f.name}`}
                        >
                          <Eye className="size-4" aria-hidden="true" />
                        </button>
                        <a
                          href={
                            props.threadId
                              ? artifactUrl(
                                  props.threadId,
                                  `outputs/${f.name}`,
                                  true,
                                )
                              : "#"
                          }
                          className={ROW_ACTION_NEUTRAL}
                          aria-label={`Download ${f.name}`}
                        >
                          <Download className="size-4" aria-hidden="true" />
                        </a>
                        <button
                          type="button"
                          onClick={() => setPendingDelete(f.name)}
                          className={ROW_ACTION_DELETE}
                          aria-label={`Delete ${f.name}`}
                        >
                          <Trash2 className="size-4" aria-hidden="true" />
                        </button>
                      </div>
                    </SettingsRow>
                  ))}
                </div>
              </StateBoundary>
            </div>
          </SettingsCard>
        )}

        {preview && (
          <Modal
            title={`Preview ${preview.name}`}
            onClose={() => setPreview(null)}
          >
            <div className="flex-1 overflow-auto p-4">
              <pre className="whitespace-pre-wrap font-mono text-xs">
                {preview.text.slice(0, 50000)}
              </pre>
            </div>
          </Modal>
        )}

        <ConfirmDialog
          open={pendingDelete !== null}
          onCancel={() => setPendingDelete(null)}
          onConfirm={async () => {
            const name = pendingDelete;
            if (!name) return;
            await onDelete(name);
            setPendingDelete(null);
          }}
          title={pendingDelete ? `Delete "${pendingDelete}"?` : "Delete file?"}
          confirmLabel="Delete"
          destructive
        />
      </div>
    </div>
  );
}
