/** Validate optional query filters with the same error used by their routes. */
export function assertAllowedFilter(
  name: string,
  value: string | undefined,
  allowed: readonly string[],
): void {
  if (value === undefined || value === "") return;
  if (!allowed.includes(value)) {
    throw new Error(
      `unknown ${name} ${JSON.stringify(value)}; expected one of ${JSON.stringify([...allowed])}`,
    );
  }
}

/** Add a query parameter only when its value is present and non-empty. */
export function setNonEmptyQueryParam(
  params: URLSearchParams,
  key: string,
  value: string | undefined,
): void {
  if (value !== undefined && value !== "") params.set(key, value);
}
