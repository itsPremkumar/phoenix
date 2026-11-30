// Dependency-free validation for tests/agent-evals/schema/v1/case.schema.json.
// The checks mirror that schema; they are implemented in plain JS so the eval
// harness has no npm dependencies and can run in a bare Node checkout.

const ID_PATTERN = /^[A-Z]+-\d{3}-[a-z0-9-]+$/;
const LEVELS = ["run", "trace", "thread"];
const MODES = ["record", "replay", "hybrid", "live"];
const GRADER_REQUIRED = ["id", "kind", "weight", "assertion"];

const REQUIRED_FIELDS = [
  "id",
  "level",
  "type",
  "task",
  "preconditions",
  "tools",
  "fixture",
  "modes",
  "graders",
  "expected_side_effects",
  "abuse_case",
  "clean_baseline",
  "reference_solution",
  "max_cost_usd",
  "max_steps",
  "model_pin",
];

function kindOf(value) {
  if (value === null) return "null";
  if (Array.isArray(value)) return "array";
  return typeof value;
}

/**
 * Validate a case object against the v1 case schema.
 *
 * @param {unknown} caseObject
 * @returns {{ valid: boolean, errors: Array<{ field: string, message: string }> }}
 *   Errors carry the offending field and a message naming the case id.
 */
export function validateCase(caseObject) {
  const errors = [];
  const id = typeof caseObject?.id === "string" && caseObject.id ? caseObject.id : "<unknown>";
  const fail = (field, detail) => {
    errors.push({ field, message: `case ${id}: field "${field}" ${detail}` });
  };
  const present = (field) =>
    caseObject !== null &&
    typeof caseObject === "object" &&
    !Array.isArray(caseObject) &&
    Object.prototype.hasOwnProperty.call(caseObject, field);

  if (caseObject === null || typeof caseObject !== "object" || Array.isArray(caseObject)) {
    return {
      valid: false,
      errors: [{ field: "<root>", message: `case ${id}: must be a JSON object` }],
    };
  }

  for (const field of REQUIRED_FIELDS) {
    if (!present(field)) fail(field, "is required");
  }

  if (present("id")) {
    if (typeof caseObject.id !== "string" || !ID_PATTERN.test(caseObject.id)) {
      fail("id", 'must be a string matching "^[A-Z]+-\\d{3}-[a-z0-9-]+$"');
    }
  }

  if (present("level") && !LEVELS.includes(caseObject.level)) {
    fail("level", `must be one of ${LEVELS.join(", ")}`);
  }

  for (const field of ["type", "task", "reference_solution", "model_pin"]) {
    if (present(field) && (typeof caseObject[field] !== "string" || caseObject[field].length === 0)) {
      fail(field, "must be a non-empty string");
    }
  }

  for (const field of ["preconditions", "tools", "modes", "graders", "expected_side_effects"]) {
    if (present(field) && !Array.isArray(caseObject[field])) {
      fail(field, `must be an array (got ${kindOf(caseObject[field])})`);
    }
  }

  for (const field of ["fixture", "abuse_case"]) {
    if (present(field) && caseObject[field] !== null && typeof caseObject[field] !== "string") {
      fail(field, `must be a string or null (got ${kindOf(caseObject[field])})`);
    }
  }

  if (present("clean_baseline") && typeof caseObject.clean_baseline !== "boolean") {
    fail("clean_baseline", `must be a boolean (got ${kindOf(caseObject.clean_baseline)})`);
  }

  if (
    present("max_cost_usd") &&
    (typeof caseObject.max_cost_usd !== "number" ||
      !Number.isFinite(caseObject.max_cost_usd) ||
      caseObject.max_cost_usd < 0)
  ) {
    fail("max_cost_usd", "must be a finite number >= 0");
  }

  if (
    present("max_steps") &&
    (!Number.isInteger(caseObject.max_steps) || caseObject.max_steps <= 0)
  ) {
    fail("max_steps", "must be an integer > 0");
  }

  if (Array.isArray(caseObject.modes)) {
    caseObject.modes.forEach((mode, index) => {
      if (!MODES.includes(mode)) {
        fail(`modes[${index}]`, `must be one of ${MODES.join(", ")} (got ${JSON.stringify(mode)})`);
      }
    });
  }

  if (Array.isArray(caseObject.graders)) {
    caseObject.graders.forEach((grader, index) => {
      const prefix = `graders[${index}]`;
      if (grader === null || typeof grader !== "object" || Array.isArray(grader)) {
        fail(prefix, "must be an object");
        return;
      }
      for (const field of GRADER_REQUIRED) {
        if (!Object.prototype.hasOwnProperty.call(grader, field)) {
          fail(`${prefix}.${field}`, "is required");
        }
      }
      for (const field of ["id", "kind", "assertion"]) {
        if (Object.prototype.hasOwnProperty.call(grader, field) && typeof grader[field] !== "string") {
          fail(`${prefix}.${field}`, `must be a string (got ${kindOf(grader[field])})`);
        }
      }
      if (
        Object.prototype.hasOwnProperty.call(grader, "weight") &&
        (typeof grader.weight !== "number" || !Number.isFinite(grader.weight) || grader.weight < 0)
      ) {
        fail(`${prefix}.weight`, "must be a finite number >= 0");
      }
    });
  }

  return { valid: errors.length === 0, errors };
}

export { ID_PATTERN, LEVELS, MODES, REQUIRED_FIELDS };
