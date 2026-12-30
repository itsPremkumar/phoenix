import { ApiClientError, apiFetch } from "./api-client";
import { asList, GATEWAY_BASE, get, pick, send } from "./http";

export interface UploadedFile {
  name: string;
  size: number;
  type: string;
}

interface UploadLimits {
  maxBytes: number;
  maxFiles: number;
  allowedTypes: ReadonlySet<string>;
}

const MAX_ARTIFACT_PREVIEW_BYTES = 200_000;

class ArtifactPreviewTooLargeError extends Error {
  constructor() {
    super("File is too large to preview — use download.");
  }
}

async function cancelArtifactBody(response: Response): Promise<void> {
  await response.body?.cancel().catch(() => undefined);
}

async function readArtifactPreview(response: Response): Promise<string> {
  const contentLength = Number(response.headers.get("content-length"));
  if (Number.isFinite(contentLength) && contentLength > MAX_ARTIFACT_PREVIEW_BYTES) {
    await cancelArtifactBody(response);
    throw new ArtifactPreviewTooLargeError();
  }

  const reader = response.body?.getReader();
  if (!reader) return "";

  let byteCount = 0;
  let text = "";
  const decoder = new TextDecoder();
  try {
    while (true) {
      const chunk = await reader.read();
      if (chunk.done) return text + decoder.decode();
      byteCount += chunk.value.byteLength;
      if (byteCount > MAX_ARTIFACT_PREVIEW_BYTES) {
        await reader.cancel().catch(() => undefined);
        throw new ArtifactPreviewTooLargeError();
      }
      text += decoder.decode(chunk.value, { stream: true });
    }
  } catch (error) {
    if (error instanceof ArtifactPreviewTooLargeError) throw error;
    throw new ApiClientError("response");
  }
}

function normalizeUploadList(data: unknown): UploadedFile[] | null {
  const hasEnvelopeList =
    data &&
    typeof data === "object" &&
    ["files", "uploads", "data"].some((key) =>
      Array.isArray((data as Record<string, unknown>)[key]),
    );
  if (!Array.isArray(data) && !hasEnvelopeList) return null;
  return asList(data, ["files", "uploads", "data"]).map((file) => ({
    name: String(pick(file, ["filename", "name", "path"], "")),
    size: Number(pick(file, ["size", "size_bytes", "bytes"], 0)),
    type: String(pick(file, ["content_type", "type"], "")),
  }));
}

export async function listUploads(threadId: string): Promise<UploadedFile[]> {
  const data = await get<unknown>(`/threads/${encodeURIComponent(threadId)}/uploads/list`);
  const uploads = normalizeUploadList(data);
  if (!uploads) throw new Error("The server returned an unreadable upload list.");
  return uploads;
}

async function listUploadsForPreflight(threadId: string): Promise<UploadedFile[]> {
  const response = await apiFetch(`/threads/${encodeURIComponent(threadId)}/uploads/list`);
  const data = await response.json().catch(() => {
    throw new ApiClientError("response");
  });
  const uploads = normalizeUploadList(data);
  if (!uploads) throw new ApiClientError("response");
  return uploads;
}

async function getUploadLimits(threadId: string): Promise<UploadLimits> {
  const response = await apiFetch(`/threads/${encodeURIComponent(threadId)}/uploads/limits`);
  const body = await response.json().catch(() => {
    throw new ApiClientError("response");
  });
  const maxBytes = Number(pick(body, ["max_bytes"], Number.NaN));
  const maxFiles = Number(pick(body, ["max_files"], Number.NaN));
  const rawAllowedTypes: unknown = pick(body, ["allowed_types"], null);
  const allowedTypes: string[] = Array.isArray(rawAllowedTypes)
    ? rawAllowedTypes.filter(
        (type: unknown): type is string => typeof type === "string" && type.length > 0,
      )
    : [];
  if (
    !Number.isSafeInteger(maxBytes) ||
    maxBytes <= 0 ||
    !Number.isSafeInteger(maxFiles) ||
    maxFiles <= 0 ||
    !Array.isArray(rawAllowedTypes) ||
    allowedTypes.length !== rawAllowedTypes.length ||
    allowedTypes.length === 0
  ) {
    throw new ApiClientError("response");
  }
  return { maxBytes, maxFiles, allowedTypes: new Set(allowedTypes) };
}

export async function uploadFiles(
  threadId: string,
  files: FileList | File[],
): Promise<UploadedFile[]> {
  // The uploads route takes JSON {filename, content, content_type}, not
  // multipart. Use apiFetch directly (as before) so transport failures keep
  // the ApiClientError type the rest of the chat shell recognizes.
  const selected = Array.from(files);
  if (selected.length === 0) return [];

  const limits = await getUploadLimits(threadId);
  const existing = await listUploadsForPreflight(threadId);
  if (existing.length + selected.length > limits.maxFiles) {
    throw new Error(`This thread can contain at most ${limits.maxFiles} uploads.`);
  }
  for (const file of selected) {
    const contentType = file.type || "application/octet-stream";
    if (file.size > limits.maxBytes) {
      throw new Error(`\`${file.name}\` is larger than the ${limits.maxBytes}-byte upload limit.`);
    }
    if (!limits.allowedTypes.has(contentType)) {
      throw new Error(`\`${file.name}\` has an unsupported file type (${contentType}).`);
    }
  }

  const results: UploadedFile[] = [];
  for (const file of selected) {
    const res = await apiFetch(`/threads/${encodeURIComponent(threadId)}/uploads`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({
        filename: file.name,
        content: await file.text(),
        content_type: file.type || "application/octet-stream",
      }),
    });
    const body = await res.json().catch(() => {
      throw new ApiClientError("response");
    });
    // The route returns a single object; older builds wrapped it in a list.
    const row = Array.isArray(body)
      ? (body[0] ?? {})
      : (body.upload ?? body.file ?? (Array.isArray(body.files) ? body.files[0] : body) ?? {});
    results.push({
      name: String(pick(row, ["filename", "name", "path"], file.name)),
      size: Number(pick(row, ["bytes", "size", "size_bytes"], file.size)),
      type: String(pick(row, ["content_type", "type"], file.type)),
    });
  }
  return results;
}

export async function deleteUpload(threadId: string, filename: string): Promise<void> {
  await send(
    `/threads/${encodeURIComponent(threadId)}/uploads/${encodeURIComponent(filename)}`,
    "DELETE",
  );
}

function artifactPath(threadId: string, path: string): string {
  const clean = path.replace(/^\/+/, "");
  return `/threads/${encodeURIComponent(threadId)}/artifacts/${clean.split("/").map(encodeURIComponent).join("/")}`;
}

/** Download URL for an artifact (opens in a new tab; active content forces download server-side). */
export function artifactUrl(threadId: string, path: string, download = false): string {
  return `${GATEWAY_BASE}${artifactPath(threadId, path)}${download ? "?download=true" : ""}`;
}

/** Fetch a text artifact for inline preview. Throws for binary/oversized content. */
export async function previewArtifact(threadId: string, path: string): Promise<string> {
  const res = await apiFetch(artifactPath(threadId, path));
  const type = (res.headers.get("content-type") || "").toLowerCase();
  if (
    !type.startsWith("text/") &&
    !type.includes("json") &&
    !type.includes("markdown") &&
    type !== ""
  ) {
    // Try decoding anyway for typical code/text without content-type
    if (!/\.(txt|md|json|yaml|yml|csv|log|py|ts|tsx|js|jsx|css|html|xml|sh)$/i.test(path)) {
      await cancelArtifactBody(res);
      throw new Error("Binary file — use download instead of preview.");
    }
  }
  return readArtifactPreview(res);
}
