/**
 * Every `/api/*` request the browser makes is answered here.
 *
 * The UI's clients address the gateway below `/api`, exactly as they did
 * before, so no client in `src/lib` had to change its address. What changed
 * is what is behind that address: the Phoenix runtime, reached through the
 * relay in `src/lib/phoenix`.
 *
 * The route handler owns the whole `/api` space, so the gateway rewrites in
 * `next.config.mjs` are not used: there is one path from the browser to the
 * runtime, and it is this one.
 */

import { relay } from "@/lib/phoenix/proxy";

/** The relay reads the runtime's answer, so nothing here may be cached. */
export const dynamic = "force-dynamic";

/** The path below `/api`, as the rules match it. */
async function apiPath(request: Request, context: { params: Promise<{ path?: string[] }> }): Promise<string> {
  const { path } = await context.params;
  const segments = path ?? [];
  return segments.length ? `/${segments.map((segment) => encodeURIComponent(segment)).join("/")}` : "";
}

async function handle(request: Request, context: { params: Promise<{ path?: string[] }> }): Promise<Response> {
  try {
    return await relay(request, await apiPath(request, context));
  } catch (error) {
    // A relay that cannot reach the runtime says so, and says why. A failed
    // request is never answered as an empty success.
    const detail = error instanceof Error ? error.message : "The Phoenix runtime could not be reached.";
    return new Response(JSON.stringify({ detail }), {
      status: 502,
      headers: { "Content-Type": "application/json" },
    });
  }
}

export async function GET(request: Request, context: { params: Promise<{ path?: string[] }> }) {
  return handle(request, context);
}

export async function POST(request: Request, context: { params: Promise<{ path?: string[] }> }) {
  return handle(request, context);
}

export async function PUT(request: Request, context: { params: Promise<{ path?: string[] }> }) {
  return handle(request, context);
}

export async function PATCH(request: Request, context: { params: Promise<{ path?: string[] }> }) {
  return handle(request, context);
}

export async function DELETE(request: Request, context: { params: Promise<{ path?: string[] }> }) {
  return handle(request, context);
}
