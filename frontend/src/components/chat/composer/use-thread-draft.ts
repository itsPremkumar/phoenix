/**
 * Per-conversation composer draft persistence.
 *
 * Responsibility: the draft string and the two effects that keep it correct.
 * A draft belongs to its conversation - a reload keeps what was typed, and a
 * thread switch saves the outgoing text under its own scope before loading the
 * next one. Keeping this together prevents the classic bug where one shared
 * string carries a half-written prompt into whichever chat is opened next.
 *
 * `draftValueRef` is returned because the queued-send settle effect runs before
 * the save effect in the same commit and must put the visible draft back after
 * dispatching a queued message.
 */
import { useEffect, useRef, useState } from "react";
import type { Dispatch, SetStateAction } from "react";
import {
  browserStorage,
  readThreadDraft,
  writeThreadDraft,
} from "@/lib/chat-experience";

export interface ThreadDraft {
  /** The composer draft for the active conversation. */
  input: string;
  setInput: Dispatch<SetStateAction<string>>;
  /** Latest draft, for effects that run before the save effect. */
  draftValueRef: { current: string };
}

export function useThreadDraft(
  initialThreadId: string | null,
  activeThreadId: string | null,
): ThreadDraft {
  const [input, setInput] = useState<string>(() =>
    readThreadDraft(browserStorage(), initialThreadId ?? "new"),
  );
  /** The scope the current draft belongs to (a thread id, or `new`). */
  const draftScopeRef = useRef<string>(initialThreadId ?? "new");
  /** The latest draft, for the switch effect that runs before the save effect. */
  const draftValueRef = useRef(input);
  useEffect(() => {
    draftValueRef.current = input;
    writeThreadDraft(browserStorage(), draftScopeRef.current, input);
  }, [input]);
  useEffect(() => {
    const next = activeThreadId ?? "new";
    if (draftScopeRef.current === next) return;
    // Save the outgoing draft under its own scope before loading the next one;
    // the [input] effect above will persist the restored text afterwards.
    writeThreadDraft(browserStorage(), draftScopeRef.current, draftValueRef.current);
    draftScopeRef.current = next;
    setInput(readThreadDraft(browserStorage(), next));
  }, [activeThreadId]);
  return { input, setInput, draftValueRef };
}
