/**
 * Path normalization shared by the frontend/API contract tests.
 *
 * Frontend modules write API paths relative to `/api` and may include the
 * prefix; the endpoint manifest stores absolute `/api/...` paths. These helpers
 * reduce both sides to comparable segments.
 */

/** Replace `${...}` (brace-aware, nested expressions included) with `{param}`. */
function replaceExpressions(value) {
  let out = '';
  for (let i = 0; i < value.length; ) {
    if (value.startsWith('${', i)) {
      let depth = 0;
      let j = i + 1;
      for (; j < value.length; j += 1) {
        if (value[j] === '{') depth += 1;
        else if (value[j] === '}') {
          depth -= 1;
          if (depth === 0) {
            j += 1;
            break;
          }
        }
      }
      if (depth !== 0) break; // unterminated: keep only the static prefix
      out += '{param}';
      i = j;
    } else {
      out += value[i];
      i += 1;
    }
  }
  return out;
}

/** Normalize a frontend or manifest path to `/segments` without query/hash. */
export function normalizePath(raw) {
  let value = replaceExpressions(String(raw).trim());
  // A template expression glued to a static segment (`/bots${suffix}`) does not
  // add a segment; drop it so the static segment stays comparable.
  value = value.replace(/([^/{])\{param\}/g, '$1');
  value = value.split('#')[0].split('?')[0];
  value = value.replace(/^https?:\/\/[^/]+/, '');
  value = value.replace(/^\/api(?=\/|$)/, '');
  value = `/${value}`.replace(/\/{2,}/g, '/').replace(/\/+$/, '');
  return value === '' ? '/' : value;
}

/** Path segments, with empty segments removed. */
export function segments(raw) {
  return normalizePath(raw).split('/').filter(Boolean);
}

function frontendSegment(segment) {
  if (segment === '{param}') return null; // wildcard
  return segment;
}

function manifestSegment(segment) {
  if (/^\{.+\}$/.test(segment) || /^:.+/.test(segment) || /^<.+>$/.test(segment)) return null;
  return segment;
}

/**
 * True when a frontend path can address a manifest path: same segment count,
 * and each segment is equal or either side is a parameter wildcard.
 */
export function matchesManifestPath(frontendPath, manifestPath) {
  const left = segments(frontendPath);
  const right = segments(manifestPath);
  if (left.length !== right.length) return false;
  return left.every((segment, index) => {
    const a = frontendSegment(segment);
    const b = manifestSegment(right[index]);
    if (a === null || b === null) return true;
    return a === b;
  });
}

/**
 * API path literals passed to the transport helpers in one frontend source
 * text. Only strings that start with `/` are kept; paths built from a variable
 * at the start (`${base}/x`) cannot be resolved statically and are skipped.
 */
export function extractApiPaths(source) {
  const paths = [];
  for (const match of source.matchAll(
    /(?:apiFetch|apiUrl|fetchImpl|EventSource|get|send)\(\s*(?:`([^`]*)`|'([^']*)'|"([^"]*)")/g,
  )) {
    const raw = match[1] ?? match[2] ?? match[3] ?? '';
    if (raw.startsWith('/')) paths.push(raw);
  }
  return paths;
}
