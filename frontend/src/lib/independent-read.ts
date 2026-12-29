import { errMsg } from "./http";

/** Apply a resource read to its separate value, loading, and error state. */
export async function runIndependentRead<T>(
  load: () => Promise<T>,
  setValue: (value: T) => void,
  setLoading: (loading: boolean) => void,
  setError: (reason: string | null) => void,
  toReason: (error: unknown) => string = errMsg,
): Promise<void> {
  setLoading(true);
  setError(null);
  try {
    setValue(await load());
  } catch (error) {
    setError(toReason(error));
  } finally {
    setLoading(false);
  }
}
