"use client";

// The Files tab.
//
// There is no room-scoped file client in this build: uploads and artifacts are
// thread-scoped (`lib/files.ts` takes a thread id), and a group room is not a
// thread. Rather than invent a read or dress the absence up as "no files", the
// tab says exactly that and links to the Files view, which does own the real
// upload/artifact listings.

import { EmptyState } from "@/components/ui";
import { workspaceViewUrlFor } from "@/lib/workspace-view";

export function FilesPanel() {
  return (
    <EmptyState
      title="No room files in this build"
      hint="Uploads and generated artifacts are listed per thread, not per group room. Open the Files view for the real listings."
      action={
        <a
          href={workspaceViewUrlFor("files")}
          className="text-xs font-semibold text-primary hover:underline"
        >
          Open Files →
        </a>
      }
    />
  );
}
