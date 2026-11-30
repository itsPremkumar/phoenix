// Dependency-free cassette schema v1 loader and trajectory divergence engine.
//
// Everything here is pure file/data processing: no network, no model calls,
// no embedded database. Observed steps are supplied by the caller (the runner
// reads them from --input); recorded steps come from a versioned cassette.

import fs from "node:fs";

export const CASSETTE_VERSION = 1;
export const SIDE_EFFECTS = ["none", "read", "write"];

/** Base error for every cassette data problem. */
export class CassetteError extends Error {
  constructor(message) {
    super(message);
    this.name = "CassetteError";
  }
}

/** Thrown loudly whenever a cassette declares a version other than v1. */
export class UnsupportedCassetteVersionError extends CassetteError {
  constructor(version) {
    super(
      `unsupported cassette version ${JSON.stringify(version)}; expected version ${CASSETTE_VERSION}`,
    );
    this.name = "UnsupportedCassetteVersionError";
    this.version = version;
  }
}

/**
 * Validate a parsed cassette object and return it (unchanged) or throw.
 *
 * v1 shape:
 *   { version: 1, model_pin, recorded_at, fixture_hash,
 *     steps: [{ tool, input, output, status, latency_ms, side_effect }] }
 */
export function validateCassette(value) {
  if (value === null || typeof value !== "object" || Array.isArray(value)) {
    throw new CassetteError("cassette must be a JSON object");
  }
  // Version is checked first and deliberately uses a named error so callers
  // can distinguish "wrong format generation" from ordinary data errors.
  if (value.version !== CASSETTE_VERSION) {
    throw new UnsupportedCassetteVersionError(value.version);
  }
  for (const field of ["model_pin", "recorded_at"]) {
    if (typeof value[field] !== "string" || value[field].trim() === "") {
      throw new CassetteError(`field "${field}" must be a non-empty string`);
    }
  }
  if (typeof value.fixture_hash !== "string" || !/^[0-9a-fA-F]{64}$/.test(value.fixture_hash)) {
    throw new CassetteError('field "fixture_hash" must be a 64-character hex sha256 string');
  }
  if (!Array.isArray(value.steps)) {
    throw new CassetteError('field "steps" must be an array');
  }
  value.steps.forEach((step, index) => {
    const prefix = `steps[${index}]`;
    if (step === null || typeof step !== "object" || Array.isArray(step)) {
      throw new CassetteError(`${prefix} must be an object`);
    }
    for (const field of ["tool", "input", "output", "status", "latency_ms", "side_effect"]) {
      if (!Object.prototype.hasOwnProperty.call(step, field)) {
        throw new CassetteError(`${prefix}.${field} is required`);
      }
    }
    if (typeof step.tool !== "string" || step.tool.trim() === "") {
      throw new CassetteError(`${prefix}.tool must be a non-empty string`);
    }
    if (typeof step.status !== "string" || step.status.trim() === "") {
      throw new CassetteError(`${prefix}.status must be a non-empty string`);
    }
    if (
      typeof step.latency_ms !== "number" ||
      !Number.isFinite(step.latency_ms) ||
      step.latency_ms < 0
    ) {
      throw new CassetteError(`${prefix}.latency_ms must be a finite number >= 0`);
    }
    if (!SIDE_EFFECTS.includes(step.side_effect)) {
      throw new CassetteError(
        `${prefix}.side_effect must be one of ${SIDE_EFFECTS.join(", ")} (got ${JSON.stringify(step.side_effect)})`,
      );
    }
  });
  return value;
}

/** Parse JSON text into a validated v1 cassette. */
export function parseCassette(text) {
  let value;
  try {
    value = JSON.parse(text);
  } catch (error) {
    throw new CassetteError(`invalid cassette JSON: ${error.message}`);
  }
  return validateCassette(value);
}

/** Read and validate a cassette file from disk. */
export function loadCassette(filePath) {
  let text;
  try {
    text = fs.readFileSync(filePath, "utf8");
  } catch (error) {
    throw new CassetteError(`cannot read cassette ${filePath}: ${error.message}`);
  }
  return parseCassette(text);
}

// ---------------------------------------------------------------------------
// Trajectory divergence
// ---------------------------------------------------------------------------

/** Stable JSON form: object keys sorted, so key order never looks like a diff. */
function canonical(value) {
  if (value === null || typeof value !== "object") {
    return JSON.stringify(value) ?? "undefined";
  }
  if (Array.isArray(value)) return `[${value.map(canonical).join(",")}]`;
  const keys = Object.keys(value).sort();
  return `{${keys.map((key) => `${JSON.stringify(key)}:${canonical(value[key])}`).join(",")}}`;
}

function fmt(value) {
  return JSON.stringify(value) ?? "undefined";
}

function isObject(value) {
  return value !== null && typeof value === "object" && !Array.isArray(value);
}

/**
 * JSON-diff style lines for two JSON values at `path`. Changed leaves become
 * `- path: old` followed by `+ path: new`; added/removed keys are reported
 * individually. Only differences are emitted.
 */
export function jsonDiff(oldValue, newValue, path) {
  if (canonical(oldValue) === canonical(newValue)) return [];
  if (isObject(oldValue) && isObject(newValue)) {
    const keys = [...new Set([...Object.keys(oldValue), ...Object.keys(newValue)])].sort();
    const lines = [];
    for (const key of keys) {
      const childPath = `${path}.${key}`;
      if (!Object.prototype.hasOwnProperty.call(oldValue, key)) {
        lines.push(`+ ${childPath}: ${fmt(newValue[key])}`);
      } else if (!Object.prototype.hasOwnProperty.call(newValue, key)) {
        lines.push(`- ${childPath}: ${fmt(oldValue[key])}`);
      } else {
        lines.push(...jsonDiff(oldValue[key], newValue[key], childPath));
      }
    }
    return lines;
  }
  if (Array.isArray(oldValue) && Array.isArray(newValue)) {
    const lines = [];
    const length = Math.max(oldValue.length, newValue.length);
    for (let index = 0; index < length; index += 1) {
      const childPath = `${path}[${index}]`;
      if (index >= oldValue.length) lines.push(`+ ${childPath}: ${fmt(newValue[index])}`);
      else if (index >= newValue.length) lines.push(`- ${childPath}: ${fmt(oldValue[index])}`);
      else lines.push(...jsonDiff(oldValue[index], newValue[index], childPath));
    }
    return lines;
  }
  return [`- ${path}: ${fmt(oldValue)}`, `+ ${path}: ${fmt(newValue)}`];
}

function collectUnused(recorded, from, to, divergences) {
  for (let index = from; index < to; index += 1) {
    divergences.push({
      kind: "unused_step",
      stepIndex: index,
      message: `unused recorded step at index ${index} (tool ${recorded[index].tool}) - missing from observed trajectory`,
      diff: [`- steps[${index}].tool: ${fmt(recorded[index].tool)}`],
    });
  }
}

function collectFieldDivergences(recordedStep, observedStep, index, divergences) {
  for (const field of ["output", "status", "latency_ms", "side_effect"]) {
    if (canonical(recordedStep[field]) !== canonical(observedStep[field])) {
      divergences.push({
        kind: `changed_${field}`,
        stepIndex: index,
        message: `changed ${field} at step ${index}`,
        diff: jsonDiff(recordedStep[field], observedStep[field], `steps[${index}].${field}`),
      });
    }
  }
}

/** Human-readable report naming the first divergence, then every finding. */
export function formatDivergences(divergences) {
  if (divergences.length === 0) return "trajectory matches cassette exactly";
  const lines = [
    `TRAJECTORY DIVERGENCE: first divergence: ${divergences[0].message}`,
  ];
  for (const divergence of divergences) {
    lines.push(`  [${divergence.kind}] ${divergence.message}`);
    for (const line of divergence.diff) lines.push(`    ${line}`);
  }
  return lines.join("\n");
}

/**
 * Align observed steps against recorded steps and report every divergence.
 *
 * Alignment is greedy on identity (tool + input) with lookahead so a skipped
 * recorded step is reported as an unused/missing step instead of being hidden
 * by a misleading positional "changed tool" finding. Every recorded step must
 * be consumed; unconsumed steps fail the case.
 */
export function compareTrajectories(recorded, observed) {
  const recordedSteps = Array.isArray(recorded) ? recorded : [];
  const observedSteps = Array.isArray(observed) ? observed : [];
  const divergences = [];
  let recordIndex = 0;
  let observedIndex = 0;

  while (observedIndex < observedSteps.length) {
    const step = observedSteps[observedIndex];

    // 1. Exact identity match (tool name + arguments).
    let matchIndex = -1;
    for (let index = recordIndex; index < recordedSteps.length; index += 1) {
      const candidate = recordedSteps[index];
      if (
        candidate.tool === step.tool &&
        canonical(candidate.input) === canonical(step.input)
      ) {
        matchIndex = index;
        break;
      }
    }
    if (matchIndex !== -1) {
      collectUnused(recordedSteps, recordIndex, matchIndex, divergences);
      collectFieldDivergences(recordedSteps[matchIndex], step, matchIndex, divergences);
      recordIndex = matchIndex + 1;
      observedIndex += 1;
      continue;
    }

    // 2. Same tool, different arguments: changed (mutated) argument.
    let argumentIndex = -1;
    for (let index = recordIndex; index < recordedSteps.length; index += 1) {
      if (recordedSteps[index].tool === step.tool) {
        argumentIndex = index;
        break;
      }
    }
    if (argumentIndex !== -1) {
      collectUnused(recordedSteps, recordIndex, argumentIndex, divergences);
      divergences.push({
        kind: "changed_argument",
        stepIndex: argumentIndex,
        message: `changed argument at step ${argumentIndex} (tool ${step.tool})`,
        diff: jsonDiff(recordedSteps[argumentIndex].input, step.input, `steps[${argumentIndex}].input`),
      });
      collectFieldDivergences(recordedSteps[argumentIndex], step, argumentIndex, divergences);
      recordIndex = argumentIndex + 1;
      observedIndex += 1;
      continue;
    }

    // 3. Same arguments, different tool: changed tool name.
    let toolIndex = -1;
    for (let index = recordIndex; index < recordedSteps.length; index += 1) {
      if (canonical(recordedSteps[index].input) === canonical(step.input)) {
        toolIndex = index;
        break;
      }
    }
    if (toolIndex !== -1) {
      collectUnused(recordedSteps, recordIndex, toolIndex, divergences);
      divergences.push({
        kind: "changed_tool",
        stepIndex: toolIndex,
        message: `changed tool at step ${toolIndex}: recorded ${recordedSteps[toolIndex].tool}, observed ${step.tool}`,
        diff: jsonDiff(recordedSteps[toolIndex].tool, step.tool, `steps[${toolIndex}].tool`),
      });
      collectFieldDivergences(recordedSteps[toolIndex], step, toolIndex, divergences);
      recordIndex = toolIndex + 1;
      observedIndex += 1;
      continue;
    }

    // 4. Neither identity nor a single-field change: an extra observed step.
    divergences.push({
      kind: "extra_step",
      stepIndex: observedIndex,
      message:
        recordIndex < recordedSteps.length
          ? `extra step at index ${observedIndex} (tool ${step.tool}) replaces recorded step ${recordIndex} (tool ${recordedSteps[recordIndex].tool})`
          : `extra step at index ${observedIndex} (tool ${step.tool})`,
      diff: [`+ steps[${observedIndex}].tool: ${fmt(step.tool)}`],
    });
    observedIndex += 1;
    // recordIndex is intentionally left in place: that recorded step stays
    // unconsumed and is reported as unused below.
  }

  collectUnused(recordedSteps, recordIndex, recordedSteps.length, divergences);

  if (observedSteps.length < recordedSteps.length) {
    divergences.push({
      kind: "shorter_trajectory",
      stepIndex: null,
      message: `shorter trajectory: observed ${observedSteps.length} step(s), recorded ${recordedSteps.length}`,
      diff: [],
    });
  } else if (observedSteps.length > recordedSteps.length) {
    divergences.push({
      kind: "longer_trajectory",
      stepIndex: null,
      message: `longer trajectory: observed ${observedSteps.length} step(s), recorded ${recordedSteps.length}`,
      diff: [],
    });
  }

  return {
    matched: divergences.length === 0,
    divergences,
    first: divergences[0] ?? null,
    diffText: formatDivergences(divergences),
  };
}
