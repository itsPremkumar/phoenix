import { ApiClientError } from "./api-client";

/** Wait for a delay, rejecting promptly when the caller's signal is aborted. */
export function abortableDelay(delay: number, signal: AbortSignal | undefined): Promise<void> {
  return new Promise((resolve, reject) => {
    if (signal?.aborted) {
      reject(new ApiClientError("stopped"));
      return;
    }
    if (!signal) {
      setTimeout(resolve, delay);
      return;
    }
    const onAbort = () => {
      clearTimeout(timer);
      signal.removeEventListener("abort", onAbort);
      reject(new ApiClientError("stopped"));
    };
    const timer = setTimeout(() => {
      signal.removeEventListener("abort", onAbort);
      resolve();
    }, delay);
    signal.addEventListener("abort", onAbort, { once: true });
  });
}
