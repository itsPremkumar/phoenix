"use client";

/**
 * The composer's voice group.
 *
 * `VoiceControls` is the single owner of microphone/speaker state, but it always
 * renders its four buttons plus a status line - and it opens a voice session on
 * mount. On an install with no speech engine that is a row of permanently
 * disabled controls plus a session that starts only to be aborted. This wrapper
 * reads the capability matrix first and renders nothing while the answer is
 * pending or when the server positively reports voice unusable.
 *
 * HONESTY RULE: a failed read is not "unavailable". When the capabilities read
 * rejects, the group is shown and `VoiceControls` discloses the real reason
 * itself; hiding controls because a read failed would be a claim about the
 * install that nothing measured.
 */

import React, { useEffect, useState } from "react";
import {
  VoiceControls,
  type VoiceControlsProps,
} from "@/components/VoiceControls";
import { getCapabilities } from "@/lib/multimodal";

export type ComposerVoiceProps = VoiceControlsProps;

/**
 * `loading` keeps the controls unmounted so no voice session is opened on
 * speculation; `unavailable` is the server's positive answer; `unknown` (a
 * failed read) still shows the controls, which explain themselves.
 */
type VoiceAvailability = "loading" | "available" | "unavailable" | "unknown";

function useVoiceAvailability(): VoiceAvailability {
  const [availability, setAvailability] = useState<VoiceAvailability>("loading");

  useEffect(() => {
    let active = true;
    void getCapabilities()
      .then((report) => {
        if (!active) return;
        const voiceBlock =
          report.voice && typeof report.voice === "object" ? report.voice : null;
        const enabled = voiceBlock?.enabled === true;
        const rows = Array.isArray(report.rows) ? report.rows : [];
        const stt = rows.some(
          (row) => row.capability === "stt" && row.status === "available",
        );
        setAvailability(enabled && stt ? "available" : "unavailable");
      })
      .catch(() => {
        // Not "unavailable": nothing measured that. The controls stay and say why.
        if (active) setAvailability("unknown");
      });
    return () => {
      active = false;
    };
  }, []);

  return availability;
}

export function ComposerVoice(props: ComposerVoiceProps) {
  const availability = useVoiceAvailability();
  if (availability === "loading" || availability === "unavailable") return null;
  return (
    <div
      role="group"
      aria-label="Voice input"
      data-composer-group="voice"
      className="flex min-w-0 items-center rounded-lg border border-border/60 bg-muted/30 px-0.5"
    >
      <VoiceControls {...props} />
    </div>
  );
}

export default ComposerVoice;
