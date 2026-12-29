import { useState } from "react";

/** The acknowledgement and result state shared by server reconciliation forms. */
export function useReconciliationDraft<Result>() {
  const [reason, setReason] = useState("");
  const [acknowledged, setAcknowledged] = useState(false);
  const [submitting, setSubmitting] = useState(false);
  const [submitError, setSubmitError] = useState<string | null>(null);
  const [result, setResult] = useState<Result | null>(null);
  return {
    reason,
    setReason,
    acknowledged,
    setAcknowledged,
    submitting,
    setSubmitting,
    submitError,
    setSubmitError,
    result,
    setResult,
  };
}
