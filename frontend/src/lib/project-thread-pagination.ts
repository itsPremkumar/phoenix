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
    throw new Error("Project conversation pagination did not advance; stopped to avoid an endless loop.");
  }
  return boundary;
}
