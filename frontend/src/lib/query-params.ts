/** Validate a required value against an allowed set. */
export function assertOneOf(name: string, value: string, allowed: readonly string[]): void {
  if (!allowed.includes(value)) {
    throw new Error(
      `unknown ${name} ${JSON.stringify(value)}; expected one of ${JSON.stringify([...allowed])}`,
    );
  }
}

/** Validate optional query filters with the same error used by their routes. */
export function assertAllowedFilter(
  name: string,
  value: string | undefined,
  allowed: readonly string[],
): void {
  if (value === undefined || value === "") return;
  assertOneOf(name, value, allowed);
}

/** Add a query parameter only when its value is present and non-empty. */
export function setNonEmptyQueryParam(
  params: URLSearchParams,
  key: string,
  value: string | undefined,
): void {
  if (value !== undefined && value !== "") params.set(key, value);
}
