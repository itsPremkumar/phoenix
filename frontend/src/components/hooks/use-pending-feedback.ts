import { useState } from "react";

/** Shared state for one pending request and its user-facing result. */
export function usePendingFeedback(initialPending: boolean) {
  const [pending, setPending] = useState(initialPending);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);

  return [pending, setPending, error, setError, notice, setNotice] as const;
}
