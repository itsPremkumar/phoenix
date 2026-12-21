import type { CapabilitiesReport, OcrCapabilityRow } from "./multimodal";

/**
 * Honest summary of the multimodal capability report for OCR status.
 *
 * The server's `ocr` row is the only authority: an engine is named only when
 * that row's status is `available`, and an available engine this UI does not
 * know is grouped as `other` instead of being guessed. The detail text is the
 * server's own explanation, kept verbatim.
 */

export type OcrEngine = "ocrs" | "tesseract" | "other" | null;

export interface OcrOptions {
  /** The named engine only when the ocr row is available; `other` for any other available engine, else null. */
  engine: OcrEngine;
  /** The server's own explanation for the current status, never rewritten here. */
  detail: string;
}

export function ocrOptions(report: CapabilitiesReport | null | undefined): OcrOptions {
  const rows = Array.isArray(report?.rows) ? report.rows : [];
  const ocr: OcrCapabilityRow | undefined = rows.find((row) => row.capability === "ocr");
  const engine: OcrEngine =
    ocr?.status !== "available"
      ? null
      : ocr.engine === "ocrs" || ocr.engine === "tesseract"
        ? ocr.engine
        : "other";
  return { engine, detail: ocr?.detail ?? "" };
}
