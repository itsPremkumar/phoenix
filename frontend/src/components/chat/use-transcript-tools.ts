/**
 * Transcript export actions and their transient state.
 *
 * Responsibility: copy the visible conversation as Markdown, download it as a
 * file, and own the "done" flag both buttons show for a moment afterwards. The
 * formatting itself lives in `lib/transcript-export`; this module only wires
 * it to the clipboard and the browser's download mechanism.
 */
import { useState } from "react";
import { exportFilename, exportTranscript } from "@/lib/transcript-export";
import { COPIED_FEEDBACK_MS, OBJECT_URL_REVOKE_MS } from "@/lib/timings";
import type { ChatMessage } from "@/types/chat";

export interface TranscriptTools {
  /** True briefly after a copy or download, for the button's label. */
  exported: boolean;
  /** Download the visible conversation as Markdown. */
  downloadTranscript: () => void;
  /** Copy the visible conversation as Markdown. */
  copyTranscript: () => Promise<void>;
}

export function useTranscriptTools(messages: ChatMessage[]): TranscriptTools {
  const [exported, setExported] = useState(false);

  /** Download the visible conversation as Markdown. */
  const downloadTranscript = () => {
    const markdown = exportTranscript(messages);
    const blob = new Blob([markdown], { type: "text/markdown;charset=utf-8" });
    const url = URL.createObjectURL(blob);
    const a = document.createElement("a");
    a.href = url;
    a.download = exportFilename();
    document.body.appendChild(a);
    a.click();
    a.remove();
    setTimeout(() => URL.revokeObjectURL(url), OBJECT_URL_REVOKE_MS);
    setExported(true);
    setTimeout(() => setExported(false), COPIED_FEEDBACK_MS);
  };

  /** Copy the visible conversation as Markdown. */
  const copyTranscript = async () => {
    try {
      await navigator.clipboard.writeText(exportTranscript(messages));
      setExported(true);
      setTimeout(() => setExported(false), COPIED_FEEDBACK_MS);
    } catch {
      /* clipboard unavailable — the button simply stays un-checked */
    }
  };

  return { exported, downloadTranscript, copyTranscript };
}
