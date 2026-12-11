"use client";

// The Files tab.
//
// Files are thread-scoped in this build: `lib/files.ts` reads uploads for a
// thread id, and the workspace only knows the shell's `threadId`. A group room
// is not a thread and has no room-scoped file read, so the tab says exactly
// that and links to the Files view, which owns the real listings - it never
// dresses the absence up as "no files".
//
// When the open conversation is a direct one, the workspace thread id does
// exist, so the real uploads client is used and every row comes from its
// answer. The caption states that the read is thread-wide, not per-agent.

import type { ReactNode } from "react";
import { FolderOpen } from "lucide-react";
import { EmptyState, ErrorBox, SkeletonList } from "@/components/ui";
import { listUploads, type UploadedFile } from "@/lib/files";
import { useAsyncRead } from "@/lib/use-async-read";
import { workspaceViewUrlFor } from "@/lib/workspace-view";
import type { MessagesModel } from "./useMessagesWorkspace";

export function FilesPanel({ model }: { model: MessagesModel }) {
  if (!model.sel) return null;

  const filesView = (
    <a
      href={workspaceViewUrlFor("files")}
      className="text-xs font-semibold text-primary hover:underline"
    >
      Open Files →
    </a>
  );

  // Only a direct conversation lives inside the workspace thread; a group room
  // has no thread id of its own to read uploads with.
  const threadId = model.sel.kind === "dm" ? model.props.threadId : null;
  if (!threadId) {
    return (
      <EmptyState
        title="Room files are not reported yet"
        hint="No room files are read for a group room in this build: uploads and generated artifacts are thread-scoped, and this room has no thread id of its own. Open the Files view for the real listings."
        action={filesView}
      />
    );
  }
  return <ThreadUploads threadId={threadId} filesView={filesView} />;
}

/** The real uploads read for one thread, with its four honest states. */
function ThreadUploads(props: { threadId: string; filesView: ReactNode }) {
  const threadId = props.threadId;
  const { read, reload } = useAsyncRead<UploadedFile[]>({
    load: () => listUploads(threadId),
    deps: [threadId],
  });

  if (read.state === "error") {
    return (
      <div className="space-y-2">
        <ErrorBox
          message={`Uploads could not be read: ${read.reason}`}
          onRetry={reload}
        />
        {props.filesView}
      </div>
    );
  }
  if (read.state === "loading") return <SkeletonList rows={3} />;
  if (read.value.length === 0) {
    return (
      <div className="space-y-2">
        <EmptyState
          title="No uploads on this thread"
          hint="The uploads read for this thread returned nothing. That is an empty list, not a failed read."
        />
        {props.filesView}
      </div>
    );
  }
  return (
    <div className="space-y-2">
      <p className="text-xs text-muted-foreground">
        Uploads are thread-scoped: these belong to the whole thread this
        conversation lives in, not to one agent.
      </p>
      <ul className="space-y-1">
        {read.value.map((file, index) => (
          <li
            key={`${file.name}-${index}`}
            className="flex items-center gap-2 rounded-lg border border-border/50 bg-card/40 px-2 py-1.5"
          >
            <FolderOpen
              className="size-3.5 shrink-0 text-muted-foreground"
              aria-hidden="true"
            />
            <span
              className="min-w-0 flex-1 truncate text-xs font-medium"
              title={file.name || "name not reported"}
            >
              {file.name || "name not reported"}
            </span>
            <span className="shrink-0 text-xs text-muted-foreground">
              {formatBytes(file.size)}
            </span>
          </li>
        ))}
      </ul>
      <p className="text-xs text-muted-foreground">
        {read.value.length} file{read.value.length === 1 ? "" : "s"}
        {read.value.some((file) => !file.type)
          ? " · some rows did not report a type"
          : ""}
      </p>
      {props.filesView}
    </div>
  );
}

/** A byte count as a short label; an unreported size is said, not shown as 0 B. */
function formatBytes(size: number): string {
  if (!Number.isFinite(size) || size <= 0) return "size not reported";
  if (size < 1024) return `${size} B`;
  if (size < 1024 * 1024) return `${(size / 1024).toFixed(1)} KB`;
  return `${(size / (1024 * 1024)).toFixed(1)} MB`;
}
