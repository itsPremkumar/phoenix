import type { CapabilitiesReport } from "./multimodal";

/**
 * Honest summary of the multimodal capability report for the voice settings UI.
 *
 * This module is pure and never invents availability: an engine is named only
 * when a capability row says `available`, and the local engine is named only
 * when that row's engine is `sherpa`. Model and voice lists carry only the
 * values the server actually reported in the voice block.
 */

export const LOCAL_SPEECH_ENGINE = "sherpa";

export interface SpeechOptions {
  /** `sherpa` when an available row names the local engine, `http` for any other available engine, else null. */
  engine: "sherpa" | "http" | null;
  /** Configured STT model names, exactly as reported (usually one). */
  sttModels: string[];
  /** Configured TTS voice names, exactly as reported (usually one). */
  ttsVoices: string[];
  /** The server's own explanation for the current status, never rewritten here. */
  detail: string;
}

export function speechOptions(report: CapabilitiesReport | null | undefined): SpeechOptions {
  const rows = Array.isArray(report?.rows) ? report.rows : [];
  const tts = rows.find((row) => row.capability === "tts");
  const stt = rows.find((row) => row.capability === "stt");
  const available = [tts, stt].filter((row) => row?.status === "available");
  const engine: SpeechOptions["engine"] =
    available.length === 0
      ? null
      : available.some((row) => row?.engine === LOCAL_SPEECH_ENGINE)
        ? "sherpa"
        : "http";
  const voice = report?.voice;
  return {
    engine,
    sttModels: voice?.stt?.model_size ? [voice.stt.model_size] : [],
    ttsVoices: voice?.tts?.voice ? [voice.tts.voice] : [],
    detail: tts?.detail || stt?.detail || voice?.detail || "",
  };
}
