import { useCallback, useEffect, useRef, useState } from "react";
import * as api from "../api";

interface ChatProps {
  threadId: string | null;
  onSelectThread: (threadId: string) => void;
}

interface Line {
  role: string;
  text: string;
}

/** One streamed event from the run endpoint.
 *
 * The runtime serializes `AgentStreamEvent` with a snake_case `type` tag:
 * `{"type":"text_delta","run_id":"…","text":"…"}`.
 */
interface StreamEvent {
  type?: string;
  text_delta?: { text: string };
  tool_call_started?: { tool: string };
  tool_call_completed?: { tool: string; is_error: boolean; output: string };
  error?: { message: string; cancelled?: boolean };
  started?: { run_id: string };
  completed?: { message_id: string; run_id: string };
}

/**
 * The chat page.
 *
 * A turn is streamed over SSE rather than polled: the old page polled the run list every
 * 700 ms, which showed the answer in pieces and cost a request every 700 ms forever.
 */
export function Chat({ threadId, onSelectThread }: ChatProps) {
  const [thread, setThread] = useState<string | null>(threadId);
  const [lines, setLines] = useState<Line[]>([]);
  const [draft, setDraft] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [runId, setRunId] = useState<string | null>(null);
  const transcript = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    setThread(threadId);
  }, [threadId]);

  const load = useCallback(async (id: string) => {
    try {
      const payload = await api.api<{ data: api.Message[] }>(
        `/api/threads/${encodeURIComponent(id)}/messages?limit=200`,
      );
      const parsed = (payload.data ?? []).map((message) => ({
        role: message.role,
        text: messageText(message.parts),
      }));
      setLines(parsed);
      setError(null);
    } catch (failure) {
      setError(failure instanceof Error ? failure.message : String(failure));
    }
  }, []);

  useEffect(() => {
    if (thread) {
      void load(thread);
    } else {
      setLines([]);
    }
  }, [thread, load]);

  useEffect(() => {
    transcript.current?.scrollTo({ top: transcript.current.scrollHeight });
  }, [lines]);

  const send = useCallback(async () => {
    const content = draft.trim();
    if (!content || busy) {
      return;
    }
    setBusy(true);
    setError(null);
    setDraft("");
    let target = thread;
    setLines((current) => [...current, { role: "user", text: content }]);
    try {
      if (!target) {
        const created = await api.api<{ data: api.Thread }>("/api/threads", {
          method: "POST",
          json: { title: content.slice(0, 80) },
        });
        target = created.data.id;
        setThread(target);
        onSelectThread(target);
      }
      await streamTurn(target, content, {
        onDelta: (text) => setLines((current) => [...current, { role: "assistant", text }]),
        onTool: (tool) =>
          setLines((current) => [...current, { role: "tool", text: `called ${tool}` }]),
        onError: (message) => setError(message),
        onRun: (id) => setRunId(id),
      });
      await load(target);
    } catch (failure) {
      setError(failure instanceof Error ? failure.message : String(failure));
    } finally {
      setBusy(false);
    }
  }, [draft, busy, thread, load, onSelectThread]);

  const cancel = useCallback(async () => {
    if (!runId) {
      return;
    }
    try {
      await api.api(`/api/runs/${encodeURIComponent(runId)}/cancel`, { method: "POST" });
    } catch (failure) {
      setError(failure instanceof Error ? failure.message : String(failure));
    }
  }, [runId]);

  return (
    <>
      <section className="panel">
        <h2>Conversation</h2>
        <div className="row">
          <span className="mono muted">
            {thread ? thread : "no session selected — the first message starts one"}
          </span>
          {thread ? (
            <button
              type="button"
              className="secondary"
              onClick={() => {
                setThread(null);
                onSelectThread("");
                setLines([]);
              }}
            >
              New session
            </button>
          ) : null}
          {runId ? (
            <button type="button" className="secondary" onClick={() => void cancel()}>
              Stop
            </button>
          ) : null}
        </div>
      </section>

      {error ? <div className="banner error">{error}</div> : null}

      <div className="transcript" ref={transcript}>
        {lines.length === 0 ? (
          <p className="muted">Nothing here yet.</p>
        ) : (
          lines.map((line, index) => (
            <div key={index} className={`message ${line.role}`}>
              <div className="role">{line.role}</div>
              {line.text}
            </div>
          ))
        )}
      </div>

      <div className="composer">
        <textarea
          value={draft}
          placeholder="Ask Phoenix to do something…"
          onChange={(event) => setDraft(event.target.value)}
          onKeyDown={(event) => {
            if (event.key === "Enter" && !event.shiftKey) {
              event.preventDefault();
              void send();
            }
          }}
        />
        <button type="button" className="primary" onClick={() => void send()} disabled={busy}>
          {busy ? "Working…" : "Send"}
        </button>
      </div>
    </>
  );
}

/** Read the text out of a message's parts. */
function messageText(parts: string): string {
  try {
    const parsed = JSON.parse(parts) as Array<{ type?: string; text?: string }>;
    if (Array.isArray(parsed)) {
      return parsed
        .filter((part) => part.type === "text" && typeof part.text === "string")
        .map((part) => part.text)
        .join("\n");
    }
  } catch {
    // The parts are not JSON; show them raw rather than losing the message.
  }
  return parts;
}

/** Stream one turn from the server. */
async function streamTurn(
  threadId: string,
  content: string,
  handlers: {
    onDelta: (text: string) => void;
    onTool: (tool: string) => void;
    onError: (message: string) => void;
    onRun: (runId: string) => void;
  },
): Promise<void> {
  const headers: Record<string, string> = { "Content-Type": "application/json" };
  const current = api.token();
  if (current) {
    headers.Authorization = `Bearer ${current}`;
  }
  const response = await fetch(
    `/api/threads/${encodeURIComponent(threadId)}/runs/stream`,
    {
      method: "POST",
      headers,
      body: JSON.stringify({ content }),
    },
  );
  if (!response.ok || !response.body) {
    const text = await response.text().catch(() => "");
    throw new api.ApiError(response.status, text || response.statusText);
  }
  const reader = response.body.getReader();
  const decoder = new TextDecoder();
  let buffer = "";
  for (;;) {
    const { done, value } = await reader.read();
    if (done) {
      break;
    }
    buffer += decoder.decode(value, { stream: true });
    // SSE frames are separated by a blank line.
    const frames = buffer.split("\n\n");
    buffer = frames.pop() ?? "";
    for (const frame of frames) {
      const data = frame
        .split("\n")
        .filter((line) => line.startsWith("data:"))
        .map((line) => line.slice(5).trim())
        .join("");
      if (!data) {
        continue;
      }
      let event: StreamEvent;
      try {
        event = JSON.parse(data) as StreamEvent;
      } catch {
        continue;
      }
      if (event.text_delta?.text) {
        handlers.onDelta(event.text_delta.text);
      } else if (event.tool_call_started?.tool) {
        handlers.onTool(event.tool_call_started.tool);
      } else if (event.error?.message) {
        handlers.onError(event.error.message);
      } else if (event.started?.run_id) {
        handlers.onRun(event.started.run_id);
      }
    }
  }
}
