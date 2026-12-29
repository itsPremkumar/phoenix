import { moduleUrl } from "./test-modules.mjs";

const apiClientStub = `
export async function apiFetch(url, init) {
  globalThis.__swarmApiCalls.push({ url, init });
  return globalThis.__swarmNextResponse();
}`;

const httpStub = `
export function errMsg(err) { return err instanceof Error ? err.message : String(err); }`;

const { subscribeSwarmEvents } = await import(
  moduleUrl("swarm-events", { stubs: { "./api-client": apiClientStub, "./http": httpStub } })
);

function streamResponse(frames) {
  const encoder = new TextEncoder();
  const body = new ReadableStream({
    start(controller) {
      for (const frame of frames) controller.enqueue(encoder.encode(frame));
      controller.close();
    },
  });
  return new Response(body, { status: 200 });
}

/** Subscribe once, feed one frame batch, and settle when the stream stops. */
export async function consumeSwarmEvents(swarmId, frames) {
  const calls = [];
  const seen = [];
  let gap = null;
  let error = null;
  let settle;
  const stopped = new Promise((resolve) => {
    settle = resolve;
  });
  globalThis.__swarmApiCalls = calls;
  globalThis.__swarmNextResponse = () => streamResponse(frames);
  const handle = subscribeSwarmEvents(swarmId, {
    onEvent: () => seen.push("event"),
    onGap: (notice) => {
      gap = notice;
      seen.push("gap");
    },
    onEnd: () => {
      seen.push("end");
      settle();
    },
    onError: (reason) => {
      error = reason;
      seen.push("error");
      settle();
    },
  });
  await stopped;
  return { calls, seen, gap, error, handle };
}
