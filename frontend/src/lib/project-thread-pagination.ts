export const PROJECT_THREAD_PAGE_SIZE = 500;

/** Walk every project-thread page while preserving each caller's row projection. */
export async function readProjectConversationPages<T extends { thread_id: string }>(
  readPage: (offset: number, limit: number) => Promise<readonly unknown[]>,
  mapRow: (entry: unknown, index: number) => T,
): Promise<T[]> {
  const all: T[] = [];
  const seen = new Set<string>();
  let offset = 0;
  let previousBoundary = "";
  for (;;) {
    const rows = (await readPage(offset, PROJECT_THREAD_PAGE_SIZE)).map(mapRow);
    previousBoundary = projectConversationPageBoundary(
      rows,
      PROJECT_THREAD_PAGE_SIZE,
      previousBoundary,
    );
    for (const row of rows) {
      if (seen.has(row.thread_id)) continue;
      seen.add(row.thread_id);
      all.push(row);
    }
    if (rows.length < PROJECT_THREAD_PAGE_SIZE) break;
    offset += rows.length;
  }
  return all;
}

/** Guard the shared project-thread offset walk against a repeated full page. */
export function projectConversationPageBoundary(
  rows: readonly { thread_id: string }[],
  pageSize: number,
  previousBoundary: string,
): string {
  const first = rows[0];
  const last = rows[rows.length - 1];
  const boundary = first && last ? `${first.thread_id}:${last.thread_id}` : "";
  if (rows.length === pageSize && boundary && boundary === previousBoundary) {
    throw new Error(
      "Project conversation pagination did not advance; stopped to avoid an endless loop.",
    );
  }
  return boundary;
}
