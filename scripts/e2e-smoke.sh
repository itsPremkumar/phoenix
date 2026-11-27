#!/usr/bin/env bash
# End-to-end smoke test for a running Phoenix server.
#
# Usage: ./scripts/e2e-smoke.sh [BASE_URL]
#   BASE_URL defaults to config/endpoints.json (or PHOENIX_URL/PHOENIX_HOST/PHOENIX_PORT)
#
# Exercises the chat loop end to end: health, model catalog, thread creation,
# a streamed agent turn (SSE), transcript persistence, run journal, memory,
# goals/tasks, and the thread-scoped cancel surface. Requires a configured
# model provider; export the provider key first (e.g. OPENROUTER_API_KEY).
set -euo pipefail

. "$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/phoenix-endpoints.sh"
BASE="${1:-${BASE:-$(phoenix_url)}}"
PASS=0
FAIL=0

check() {
  local name="$1" condition="$2"
  if eval "$condition"; then
    PASS=$((PASS + 1)); echo "PASS  $name"
  else
    FAIL=$((FAIL + 1)); echo "FAIL  $name"
  fi
}

echo "== Phoenix E2E smoke against $BASE =="

# 1. Probes
PROBES=$(curl -s -o /dev/null -w "%{http_code}" "$BASE/api/live")
check "GET /api/live answers 200" "[ '$PROBES' = '200' ]"
READY=$(curl -s "$BASE/api/ready")
check "GET /api/ready reports ready" "echo '$READY' | grep -q '\"status\":\"ready\"'"

# 2. Model catalog
MODELS=$(curl -s "$BASE/api/models")
check "GET /api/models lists at least one configured model" "echo '$MODELS' | grep -q '\"id\":'"

# 3. Thread lifecycle
THREAD=$(curl -s -X POST "$BASE/api/threads" -H 'content-type: application/json' \
  -d '{"title":"e2e smoke thread"}')
THREAD_ID=$(echo "$THREAD" | sed -n 's/.*"id":"\([^"]*\)".*/\1/p')
check "POST /api/threads creates a thread" "[ -n '$THREAD_ID' ]"

# 4. Streamed agent turn (SSE). The stream ends when the run completes.
PROMPT="Reply with exactly the word: ACKNOWLEDGED"
SSE=$(curl -s -N --max-time 120 -X POST \
  "$BASE/api/threads/$THREAD_ID/runs/stream" \
  -H 'content-type: application/json' -d "{\"content\":\"$PROMPT\"}")
check "POST /threads/{id}/runs/stream emits a started event" \
  "echo \"\$SSE\" | grep -q '\"type\":\"started\"'"
check "stream emits text deltas" \
  "echo \"\$SSE\" | grep -q '\"type\":\"text_delta\"'"
check "stream completes" \
  "echo \"\$SSE\" | grep -q '\"type\":\"completed\"'"

# 5. Transcript persisted
MESSAGES=$(curl -s "$BASE/api/threads/$THREAD_ID/messages")
check "GET /threads/{id}/messages persisted the user turn" \
  "echo \"\$MESSAGES\" | grep -q 'ACKNOWLEDGED'"
check "transcript persisted an assistant reply" \
  "echo \"\$MESSAGES\" | grep -q '\"role\":\"assistant\"'"

# 6. Run journal
RUNS=$(curl -s "$BASE/api/threads/$THREAD_ID/runs")
RUN_ID=$(echo "$RUNS" | sed -n 's/.*"id":"\([^"]*\)".*/\1/p' | head -1)
check "GET /threads/{id}/runs recorded the run" "[ -n '$RUN_ID' ]"
if [ -n "$RUN_ID" ]; then
  EVENTS=$(curl -s "$BASE/api/runs/$RUN_ID/events")
  check "GET /runs/{id}/events has a journal" \
    "echo \"\$EVENTS\" | grep -q 'data'"
fi

# 7. Memory write + read
MEM=$(curl -s -X POST "$BASE/api/memory" -H 'content-type: application/json' \
  -d '{"kind":"semantic","content":"The e2e smoke test ran against this workspace."}')
check "POST /api/memory writes a record" "echo '$MEM' | grep -q 'id'"

# 8. Goal + task
GOAL=$(curl -s -X POST "$BASE/api/goals" -H 'content-type: application/json' \
  -d '{"title":"e2e smoke goal","description":"created by scripts/e2e-smoke.sh"}')
GOAL_ID=$(echo "$GOAL" | sed -n 's/.*"id":"\([^"]*\)".*/\1/p')
check "POST /api/goals creates a goal" "[ -n '$GOAL_ID' ]"
if [ -n "$GOAL_ID" ]; then
  TASK=$(curl -s -X POST "$BASE/api/goals/$GOAL_ID/tasks" \
    -H 'content-type: application/json' \
    -d '{"title":"smoke task","description":"no-op","role":"researcher"}')
  check "POST /api/goals/{id}/tasks creates a task" "echo '$TASK' | grep -q 'id'"
fi

# 9. Thread-scoped cancel surface (the operator UI Stop button)
CANCEL=$(curl -s -o /dev/null -w "%{http_code}" -X POST \
  "$BASE/api/threads/$THREAD_ID/runs/00000000-0000-0000-0000-000000000000/cancel")
check "thread-scoped cancel answers 404 for an unrelated run id" \
  "[ '$CANCEL' = '404' ]"

# 10. Served browser UI (vite emits hashed entry names — read them from index.html)
INDEX=$(curl -s "$BASE/")
check "GET / serves the built workspace UI" "echo \"$INDEX\" | grep -q '<script'"
ENTRY=$(echo "$INDEX" | grep -o "/assets/[^ ]*js" | head -1)
check "index.html references a built entry asset" "[ -n '$ENTRY' ]"
ASSET=$(curl -s -o /dev/null -w "%{http_code}" "$BASE$ENTRY")
check "the built entry asset is served" "[ '$ASSET' = '200' ]"
