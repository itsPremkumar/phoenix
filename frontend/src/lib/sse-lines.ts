export interface SseLineDrainResult {
  /** Text after the last complete line processed by this call. */
  buffer: string;
  /** False when the line consumer asked the stream to stop. */
  continueReading: boolean;
}

/**
 * Consume complete SSE lines from a decoded buffer.
 *
 * A trailing carriage return is held until another chunk arrives unless this
 * is the final drain, so a CRLF delimiter split across chunks remains one line
 * ending. `onLine` receives the delimiter width in characters for byte-limit
 * accounting and may return false to stop after the current line.
 */
export function drainSseLines(
  source: string,
  final: boolean,
  onLine: (line: string, delimiterBytes: number) => boolean | undefined,
): SseLineDrainResult {
  let buffer = source;
  for (;;) {
    const index = buffer.search(/[\r\n]/);
    if (index < 0 || (!final && buffer[index] === "\r" && index === buffer.length - 1)) {
      break;
    }
    const delimiterBytes = buffer[index] === "\r" && buffer[index + 1] === "\n" ? 2 : 1;
    const line = buffer.slice(0, index);
    buffer = buffer.slice(index + delimiterBytes);
    if (onLine(line, delimiterBytes) === false) {
      return { buffer, continueReading: false };
    }
  }
  return { buffer, continueReading: true };
}
