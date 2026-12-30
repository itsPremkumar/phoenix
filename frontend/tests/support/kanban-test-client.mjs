import { controllableHttpStubUrl, moduleUrl, stubUrl } from "./test-modules.mjs";

const SSE_STUB_URL = stubUrl("export function subscribeSseChannel() { return () => {}; }");

/** Shared Kanban client wiring for isolated client-contract tests. */
export function createKanbanModuleUrl(httpUrl = controllableHttpStubUrl()) {
  return moduleUrl("kanban", {
    stubs: { "./http": httpUrl, "./sse-channel": SSE_STUB_URL },
  });
}

/** Create one isolated Kanban module and its matching controllable transport. */
export async function createKanbanTestClient() {
  const httpUrl = controllableHttpStubUrl();
  const kanban = await import(createKanbanModuleUrl(httpUrl));
  const { setHttpHandler } = await import(httpUrl);
  return { httpUrl, kanban, setHttpHandler };
}

/** A complete server card row with explicit fields and focused overrides. */
export function serverKanbanCard(overrides = {}) {
  return {
    id: "card-1",
    title: "A card",
    description: null,
    status: "todo",
    column_id: "todo",
    priority: "medium",
    assignee: null,
    project_id: null,
    project_name: null,
    dependencies: [],
    files: [],
    progress: null,
    deadline: null,
    blocked_reason: null,
    evidence: null,
    tests: null,
    history: [],
    attachments: [],
    estimate_hours: null,
    time_spent_seconds: 0,
    work_sessions: [],
    server_id: null,
    company_id: null,
    created_at: "2026-12-17T09:00:00Z",
    updated_at: "2026-12-17T09:00:00Z",
    ...overrides,
  };
}

/** Assert the full-card sync route writes one identified card to one board. */
export function assertSingleCardSync(
  assert,
  sync,
  { boardId = "default", cardId = "card-1" } = {},
) {
  assert.equal(sync.method, "POST");
  assert.equal(sync.payload.board_id, boardId);
  assert.equal(sync.payload.cards.length, 1);
  assert.equal(sync.payload.cards[0].id, cardId);
  return sync.payload.cards[0];
}
