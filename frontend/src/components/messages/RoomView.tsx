"use client";

// The open conversation: the chat window (header, transcript, composer) and
// the context rail.

import { ContextRail } from "./ContextRail";
import { MessageComposer } from "./MessageComposer";
import { RoomHeader } from "./RoomHeader";
import { RoomTranscript } from "./RoomTranscript";
import type { MessagesModel } from "./useMessagesWorkspace";

export function RoomView({ model }: { model: MessagesModel }) {
  // The shell mounts this view only for an open conversation.
  if (!model.sel) return null;
  // The workspace input is the shell's props, already read by the hook; the
  // project handler rides it down to the group profile in the Details tab.
  const props = model.props;

  return (
    <div className="relative flex h-full min-h-0">
      {/* ── Chat window ── */}
      <section
        className="flex flex-1 flex-col min-w-0 min-h-0 bg-background"
        aria-label="Messages"
      >
        <RoomHeader model={model} />
        <RoomTranscript model={model} />
        <MessageComposer model={model} />
      </section>

      {/* ── Context rail ── */}
      <ContextRail
        model={model}
        onOpenProjectDetails={props.onOpenProjectDetails}
      />
    </div>
  );
}
