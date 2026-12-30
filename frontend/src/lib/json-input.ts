/** Parse form-entered JSON while retaining the field label and parse reason. */
export function parseJsonInput(text: string, what: string): unknown {
  try {
    return JSON.parse(text);
  } catch (error) {
    throw new Error(
      `${what} must be valid JSON — ${error instanceof Error ? error.message : String(error)}`,
    );
  }
}
