import { strOrNull } from "./coerce";

export interface SentinelSignalBodyFields {
  kind: string | null;
  severity: string | null;
  subject: string | null;
  detail: string | null;
  report_id: string | null;
  at: string | null;
}

/** Map the signal details shared by the Sentinel and Supervisor read clients. */
export function sentinelSignalBodyFields(body: Record<string, unknown>): SentinelSignalBodyFields {
  return {
    kind: strOrNull(body["kind"]),
    severity: strOrNull(body["severity"]),
    subject: strOrNull(body["subject"]),
    detail: strOrNull(body["detail"]),
    report_id: strOrNull(body["report_id"]),
    at: strOrNull(body["at"]),
  };
}
