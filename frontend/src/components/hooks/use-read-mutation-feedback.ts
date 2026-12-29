import { useState } from "react";

/** Keep a list read's failure separate from failures caused by its mutations. */
export function useReadMutationFeedback(initialLoading: boolean) {
  const [loading, setLoading] = useState(initialLoading);
  const [listError, setListError] = useState<string | null>(null);
  const [actionError, setActionError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);

  return [
    loading,
    setLoading,
    listError,
    setListError,
    actionError,
    setActionError,
    notice,
    setNotice,
  ] as const;
}
