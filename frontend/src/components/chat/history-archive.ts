import type { ChatMessage, Thread } from "@/types/chat";
import { fetchThreadHistoryResult } from "@/lib/api";
import { errMsg } from "@/lib/http";
import { listUploads } from "@/lib/files";
import {
  loadStore,
  archiveMarker,
  markThreadArchived,
  setLocalMessages,
} from "@/lib/history-store";

function looksLikeUnsentDraft(thread: Thread): boolean {
  const title = thread.title.trim().toLowerCase();
  return title === "new conversation" || title.startsWith("chat with ");
}

/** Bounded background fan-out: never open one request per thread at once. */
const ARCHIVE_BATCH_SIZE = 3;

function threadLabel(thread: Thread): string {
  return thread.title.trim() || thread.thread_id;
}

/**
 * Hide only server-confirmed empty drafts from the visible list.
 *
 * A thread is hidden ONLY when all three checks succeed: the server returned a
 * complete (non-partial) empty message list AND the server confirmed an empty
 * upload list. A failed read, a partial page, or an unreadable upload list are
 * all treated as "not proven empty", so local history can never be hidden
 * behind a load failure.
 *
 * `knownLocalMessages` lets a caller that already loaded the archive reuse it
 * instead of reading every stored message a second time; when it cannot be
 * supplied the archive is read here.
 */
export async function hideConfirmedEmptyDrafts(
  threads: Thread[],
  knownLocalMessages?: Record<string, ChatMessage[]>,
): Promise<{ visible: Thread[]; notes: string[] }> {
  const notes: string[] = [];
  let localMessages: Record<string, ChatMessage[]>;
  if (knownLocalMessages) {
    localMessages = knownLocalMessages;
  } else {
    try {
      localMessages = (await loadStore()).messages;
    } catch {
      // Inability to inspect the archive is not proof that a thread is empty.
      // Keep every server row visible rather than risking hidden local history.
      return { visible: threads, notes: [] };
    }
  }
  const candidates = threads.filter(
    (thread) =>
      looksLikeUnsentDraft(thread) &&
      (localMessages[thread.thread_id]?.length ?? 0) === 0,
  );
  const empty = new Set<string>();
  for (
    let offset = 0;
    offset < candidates.length;
    offset += ARCHIVE_BATCH_SIZE
  ) {
    const checks = await Promise.all(
      candidates
        .slice(offset, offset + ARCHIVE_BATCH_SIZE)
        .map(async (thread) => ({
          thread,
          history: await fetchThreadHistoryResult(thread.thread_id),
        })),
    );
    for (const { thread, history } of checks) {
      if (!history.ok) continue;
      if (history.incomplete) {
        // A partial page cannot prove the thread is empty.
        notes.push(
          `${threadLabel(thread)}: partial history — ${history.incomplete}`,
        );
        continue;
      }
      if (history.value.length === 0) {
        try {
          const uploads = await listUploads(thread.thread_id);
          if (uploads.length === 0) empty.add(thread.thread_id);
        } catch (error) {
          // Failed upload inspection is not proof that the thread is empty.
          notes.push(
            `${threadLabel(thread)}: uploads unavailable — ${errMsg(error)}`,
          );
        }
      } else {
        try {
          await setLocalMessages(thread.thread_id, history.value);
        } catch (error) {
          notes.push(
            `${threadLabel(thread)}: local write failed — ${errMsg(error)}`,
          );
        }
      }
    }
  }
  return {
    visible: threads.filter((thread) => !empty.has(thread.thread_id)),
    notes,
  };
}

/**
 * Copy server conversations into the bounded local archive.
 *
 * This runs in the background, in small batches. A server revision already
 * archived at the same `updated_at` is skipped, so a reload does not re-read
 * and re-copy every thread. The store itself applies per-thread, global and
 * TTL/LRU bounds. Partial pages are archived too — they are real history — and
 * the truncation is reported instead of being presented as a complete copy.
 */
async function archiveServerHistory(threads: Thread[]): Promise<string[]> {
  const notes: string[] = [];
  let archived = 0;
  for (let offset = 0; offset < threads.length; offset += ARCHIVE_BATCH_SIZE) {
    const batch = threads.slice(offset, offset + ARCHIVE_BATCH_SIZE);
    const results = await Promise.all(
      batch.map(async (thread) => {
        const marker = await archiveMarker(thread.thread_id).catch(() => null);
        if (marker && marker.updatedAt === thread.updated_at && marker.count > 0) {
          return { thread, history: null as null, alreadyArchived: true };
        }
        return {
          thread,
          history: await fetchThreadHistoryResult(thread.thread_id),
          alreadyArchived: false,
        };
      }),
    );
    for (const { thread, history, alreadyArchived } of results) {
      if (alreadyArchived) continue;
      if (!history || !history.ok) {
        // Keep the thread visible with whatever local copy exists.
        notes.push(`${threadLabel(thread)}: ${history?.error ?? "archive marker unavailable"}`);
        continue;
      }
      if (history.incomplete) {
        notes.push(
          `${threadLabel(thread)}: archived partially — ${history.incomplete}`,
        );
      }
      if (history.value.length === 0) continue;
      try {
        await setLocalMessages(thread.thread_id, history.value);
        await markThreadArchived(thread.thread_id, thread.updated_at ?? "", history.value.length);
        archived += 1;
      } catch (error) {
        notes.push(
          `${threadLabel(thread)}: local write failed — ${errMsg(error)}`,
        );
      }
    }
  }
  if (notes.length === 0) return [];
  const shown = notes.slice(0, 2);
  const extra = notes.length - shown.length;
  return [
    `Saved ${archived} conversation${archived === 1 ? "" : "s"} on this computer. ${notes.length} could not be fully saved${
      extra > 0 ? ` (${extra} more)` : ""
    }: ${shown.join("; ")}`,
  ];
}

/**
 * Kick off the background archive unless one is already walking the same
 * history, and surface its notice only when something needed attention.
 */
export function startHistoryArchive(
  threads: Thread[],
  archiveInFlightRef: { current: boolean },
  flash: (message: string) => void,
): void {
  if (archiveInFlightRef.current) return;
  archiveInFlightRef.current = true;
  void archiveServerHistory(threads)
    .then((notices) => {
      for (const notice of notices) flash(notice);
    })
    .catch((error) => console.error("Local history archive failed:", error))
    .finally(() => {
      archiveInFlightRef.current = false;
    });
}
