import assert from "node:assert/strict";

/** Return a source slice from one marker through the next, requiring both. */
export function sliceThroughMarkers(source, startMarker, endMarker) {
  const start = source.indexOf(startMarker);
  assert.notEqual(start, -1, `expected ${JSON.stringify(startMarker)} in the source`);
  const end = source.indexOf(endMarker, start);
  assert.notEqual(end, -1, `expected ${JSON.stringify(endMarker)} after it`);
  return source.slice(start, end + endMarker.length);
}

/** Return all source from a required marker to the end. */
export function sliceAfterMarker(source, marker) {
  const start = source.indexOf(marker);
  assert.notEqual(start, -1, `expected ${JSON.stringify(marker)} in the source`);
  return source.slice(start);
}
