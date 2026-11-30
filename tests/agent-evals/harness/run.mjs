#!/usr/bin/env node
// Dependency-free agent-eval runner. Replay mode grades declarative assertions
// only: no network, no model calls, no embedded database.

import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { validateCase } from "./schema.mjs";

const HERE = path.dirname(fileURLToPath(import.meta.url));
const EVAL_ROOT = path.resolve(HERE, "..");
const CASES_DIR = path.join(EVAL_ROOT, "cases");
const CASSETTES_DIR = path.join(EVAL_ROOT, "cassettes");
const REPORTS_DIR = path.join(EVAL_ROOT, "reports");
const MODES = ["record", "replay", "hybrid", "live"];
const DETERMINISTIC_GRADER_KINDS = ["javascript"];

// ---------------------------------------------------------------------------
// Tiny safe assertion evaluator (no eval, no Function, no globals)
// ---------------------------------------------------------------------------

function tokenize(expression) {
  const tokens = [];
  let offset = 0;
  while (offset < expression.length) {
    const rest = expression.slice(offset);
    const ch = expression[offset];
    if (/\s/.test(ch)) {
      offset += 1;
      continue;
    }
    let match = /^(?:===|!==|==|!=|<=|>=|&&|\|\|)/.exec(rest);
    if (match) {
      tokens.push({ type: "op", value: match[0] });
      offset += match[0].length;
      continue;
    }
    match = /^(?:\d+(?:\.\d*)?|\.\d+)(?:[eE][+-]?\d+)?/.exec(rest);
    if (match) {
      tokens.push({ type: "number", value: Number(match[0]) });
      offset += match[0].length;
      continue;
    }
    if (ch === '"' || ch === "'") {
      let cursor = offset + 1;
      let value = "";
      let closed = false;
      while (cursor < expression.length) {
        const current = expression[cursor];
        if (current === "\\") {
          if (cursor + 1 >= expression.length) break;
          value += expression[cursor + 1];
          cursor += 2;
          continue;
        }
        if (current === ch) {
          closed = true;
          cursor += 1;
          break;
        }
        value += current;
        cursor += 1;
      }
      if (!closed) throw new Error("unterminated string in assertion");
      tokens.push({ type: "string", value });
      offset = cursor;
      continue;
    }
    match = /^[A-Za-z_$][A-Za-z0-9_$]*/.exec(rest);
    if (match) {
      tokens.push({ type: "ident", value: match[0] });
      offset += match[0].length;
      continue;
    }
    if ("+-*/!<>().,".includes(ch)) {
      tokens.push({ type: "op", value: ch });
      offset += 1;
      continue;
    }
    throw new Error(`unexpected character ${JSON.stringify(ch)} at offset ${offset} in assertion`);
  }
  tokens.push({ type: "eof", value: null });
  return tokens;
}

class ExpressionParser {
  constructor(tokens) {
    this.tokens = tokens;
    this.position = 0;
  }

  peek() {
    return this.tokens[this.position];
  }

  next() {
    return this.tokens[this.position++];
  }

  matchOp(...operators) {
    const token = this.peek();
    if (token.type === "op" && operators.includes(token.value)) {
      this.position += 1;
      return token.value;
    }
    return null;
  }

  expectOp(operator) {
    if (this.matchOp(operator) === null) {
      throw new Error(`expected "${operator}" in assertion`);
    }
  }

  parse() {
    const node = this.parseOr();
    if (this.peek().type !== "eof") {
      throw new Error(`unexpected token ${JSON.stringify(this.peek().value)} in assertion`);
    }
    return node;
  }

  parseOr() {
    let left = this.parseAnd();
    let operator;
    while ((operator = this.matchOp("||")) !== null) {
      left = { kind: "binary", operator, left, right: this.parseAnd() };
    }
    return left;
  }

  parseAnd() {
    let left = this.parseEquality();
    let operator;
    while ((operator = this.matchOp("&&")) !== null) {
      left = { kind: "binary", operator, left, right: this.parseEquality() };
    }
    return left;
  }

  parseEquality() {
    let left = this.parseComparison();
    let operator;
    while ((operator = this.matchOp("===", "!==", "==", "!=")) !== null) {
      left = { kind: "binary", operator, left, right: this.parseComparison() };
    }
    return left;
  }

  parseComparison() {
    let left = this.parseAdditive();
    let operator;
    while ((operator = this.matchOp("<", "<=", ">", ">=")) !== null) {
      left = { kind: "binary", operator, left, right: this.parseAdditive() };
    }
    return left;
  }

  parseAdditive() {
    let left = this.parseMultiplicative();
    let operator;
    while ((operator = this.matchOp("+", "-")) !== null) {
      left = { kind: "binary", operator, left, right: this.parseMultiplicative() };
    }
    return left;
  }

  parseMultiplicative() {
    let left = this.parseUnary();
    let operator;
    while ((operator = this.matchOp("*", "/")) !== null) {
      left = { kind: "binary", operator, left, right: this.parseUnary() };
    }
    return left;
  }

  parseUnary() {
    const operator = this.matchOp("!", "-");
    if (operator !== null) {
      return { kind: "unary", operator, operand: this.parseUnary() };
    }
    return this.parsePrimary();
  }

  parsePrimary() {
    const token = this.next();
    if (token.type === "number" || token.type === "string") {
      return { kind: "literal", value: token.value };
    }
    if (token.type === "op" && token.value === "(") {
      const node = this.parseOr();
      this.expectOp(")");
      return node;
    }
    if (token.type === "ident") {
      if (token.value === "true") return { kind: "literal", value: true };
      if (token.value === "false") return { kind: "literal", value: false };
      if (token.value === "null") return { kind: "literal", value: null };
      if (token.value === "abs") {
        this.expectOp("(");
        const operand = this.parseOr();
        this.expectOp(")");
        return { kind: "call", name: "abs", operand };
      }
      if (token.value !== "input") {
        throw new Error(`only paths rooted at "input" are allowed (got "${token.value}")`);
      }
      const pathParts = [];
      while (this.peek().type === "op" && this.peek().value === ".") {
        this.next();
        const property = this.next();
        if (property.type !== "ident") throw new Error('expected property name after "."');
        pathParts.push(property.value);
      }
      return { kind: "path", path: pathParts };
    }
    throw new Error(`unexpected token ${JSON.stringify(token.value)} in assertion`);
  }
}

function isNullish(value) {
  return value === null || value === undefined;
}

function finiteNumber(value, operator) {
  if (typeof value !== "number" || !Number.isFinite(value)) {
    throw new Error(`operator "${operator}" requires a finite number`);
  }
  return value;
}

function evaluateNode(node, input) {
  switch (node.kind) {
    case "literal":
      return node.value;
    case "path": {
      let value = input;
      for (const property of node.path) {
        if (
          value === null ||
          typeof value !== "object" ||
          !Object.prototype.hasOwnProperty.call(value, property)
        ) {
          return undefined;
        }
        value = value[property];
      }
      return value;
    }
    case "call": {
      const value = evaluateNode(node.operand, input);
      return Math.abs(finiteNumber(value, node.name));
    }
    case "unary": {
      const value = evaluateNode(node.operand, input);
      if (node.operator === "!") return !value;
      return -finiteNumber(value, node.operator);
    }
    case "binary": {
      const left = evaluateNode(node.left, input);
      if (node.operator === "&&") return Boolean(left) && Boolean(evaluateNode(node.right, input));
      if (node.operator === "||") return Boolean(left) || Boolean(evaluateNode(node.right, input));
      const right = evaluateNode(node.right, input);
      switch (node.operator) {
        case "===":
          return left === right;
        case "!==":
          return left !== right;
        case "==":
          if (isNullish(left) && isNullish(right)) return true;
          return !isNullish(left) && !isNullish(right) && left === right;
        case "!=":
          if (isNullish(left) && isNullish(right)) return false;
          return isNullish(left) || isNullish(right) || left !== right;
        case "<":
          return finiteNumber(left, node.operator) < finiteNumber(right, node.operator);
        case "<=":
          return finiteNumber(left, node.operator) <= finiteNumber(right, node.operator);
        case ">":
          return finiteNumber(left, node.operator) > finiteNumber(right, node.operator);
        case ">=":
          return finiteNumber(left, node.operator) >= finiteNumber(right, node.operator);
        case "+":
          return finiteNumber(left, node.operator) + finiteNumber(right, node.operator);
        case "-":
          return finiteNumber(left, node.operator) - finiteNumber(right, node.operator);
        case "*":
          return finiteNumber(left, node.operator) * finiteNumber(right, node.operator);
        case "/":
          return finiteNumber(left, node.operator) / finiteNumber(right, node.operator);
        default:
          throw new Error(`unsupported operator "${node.operator}" in assertion`);
      }
    }
    default:
      throw new Error("unsupported expression node in assertion");
  }
}

/** Evaluate one declarative assertion against the provided input object. */
export function evaluateAssertion(expression, input) {
  if (typeof expression !== "string" || expression.trim() === "") {
    throw new Error("assertion must be a non-empty expression string");
  }
  const ast = new ExpressionParser(tokenize(expression)).parse();
  const value = evaluateNode(ast, input);
  if (typeof value !== "boolean") {
    throw new Error(`assertion must evaluate to a boolean (got ${JSON.stringify(value)})`);
  }
  return value;
}

// ---------------------------------------------------------------------------
// Case loading and report writing
// ---------------------------------------------------------------------------

/** Find `<id>.json` recursively under casesDir; return null when absent. */
export function resolveCasePath(casesDir, id) {
  const fileName = `${id}.json`;
  const stack = [casesDir];
  while (stack.length > 0) {
    const directory = stack.pop();
    let entries;
    try {
      entries = fs.readdirSync(directory, { withFileTypes: true });
    } catch {
      continue;
    }
    for (const entry of entries) {
      const candidate = path.join(directory, entry.name);
      if (entry.isDirectory()) stack.push(candidate);
      else if (entry.isFile() && entry.name === fileName) return candidate;
    }
  }
  return null;
}

/** Load and parse a case by id. Throws a message naming the id on failure. */
export function loadCase(casesDir, id) {
  const casePath = resolveCasePath(casesDir, id);
  if (casePath === null) {
    throw new Error(`case not found: ${id} (searched ${casesDir})`);
  }
  let caseObject;
  try {
    caseObject = JSON.parse(fs.readFileSync(casePath, "utf8"));
  } catch (error) {
    throw new Error(`invalid case JSON for ${id}: ${error.message}`);
  }
  return { caseObject, casePath };
}

function resolveModelPin(caseObject, env) {
  const fromEnv = env.PHOENIX_MODEL_PIN;
  if (typeof fromEnv === "string" && fromEnv.trim() !== "") return fromEnv;
  return caseObject.model_pin;
}

function safeFileName(value) {
  return String(value).replace(/[^A-Za-z0-9._-]/g, "_");
}

/**
 * Run one case and write its report. Never throws for data problems: every
 * failure becomes a FAIL verdict with a reason in the returned result.
 */
export function runCase({
  caseId,
  mode = "replay",
  input,
  casesDir = CASES_DIR,
  cassettesDir = CASSETTES_DIR,
  reportsDir = REPORTS_DIR,
  env = process.env,
  preflightErrors = [],
} = {}) {
  const reasons = [...preflightErrors];
  const scores = { total_weight: 0, earned_weight: 0, score: 0, graders: [] };
  let verdict = "FAIL";
  let modelPin = null;
  let fixture = null;
  let cassettePath = null;

  const finalize = () => {
    scores.score = scores.total_weight > 0 ? scores.earned_weight / scores.total_weight : 0;
    const report = {
      case_id: caseId ?? null,
      mode,
      model_pin: modelPin,
      fixture,
      scores,
      verdict,
      reasons,
      transcript_path: `reports/${safeFileName(caseId)}/<run-id>.json`,
      transcript_status: "placeholder",
      cassette_path:
        cassettePath === null ? null : path.relative(EVAL_ROOT, cassettePath).split(path.sep).join("/"),
      created_at: new Date().toISOString(),
    };
    const directory = path.join(reportsDir, safeFileName(caseId));
    fs.mkdirSync(directory, { recursive: true });
    const timestamp = `${new Date().toISOString().replace(/[:.]/g, "-")}-${process.pid}`;
    const reportPath = path.join(directory, `${timestamp}.json`);
    fs.writeFileSync(reportPath, `${JSON.stringify(report, null, 2)}\n`);
    return { ...report, reportPath };
  };

  let caseObject;
  try {
    ({ caseObject } = loadCase(casesDir, caseId));
  } catch (error) {
    reasons.push(error.message);
    return finalize();
  }

  const validation = validateCase(caseObject);
  if (!validation.valid) {
    reasons.push(...validation.errors.map((error) => error.message));
    return finalize();
  }

  fixture = caseObject.fixture;
  modelPin = resolveModelPin(caseObject, env);

  if (!MODES.includes(mode)) {
    reasons.push(`invalid mode "${mode}"; expected one of ${MODES.join(", ")}`);
    return finalize();
  }
  if (mode !== "replay") {
    reasons.push(
      `mode "${mode}" is not implemented in T0: deterministic grading is available only in replay mode; no model or tool calls were made`,
    );
    return finalize();
  }

  const candidateCassette = path.join(cassettesDir, safeFileName(caseId), "cassette.json");
  let observedInput = input;
  if (fs.existsSync(candidateCassette)) {
    cassettePath = candidateCassette;
    try {
      const cassette = JSON.parse(fs.readFileSync(candidateCassette, "utf8"));
      if (observedInput === undefined) observedInput = cassette.input ?? null;
    } catch (error) {
      reasons.push(`invalid cassette ${candidateCassette}: ${error.message}`);
      return finalize();
    }
  } else if (observedInput === undefined) {
    reasons.push(
      `missing cassette: ${candidateCassette} (no recorded tool I/O; pass --input <file.json> for pure-logic cases)`,
    );
    return finalize();
  }

  if (
    observedInput === null ||
    typeof observedInput !== "object" ||
    Array.isArray(observedInput)
  ) {
    reasons.push("invalid fixture input: expected a JSON object");
    return finalize();
  }

  const deterministic = caseObject.graders.filter((grader) =>
    DETERMINISTIC_GRADER_KINDS.includes(grader.kind),
  );
  for (const grader of deterministic) {
    let passed = false;
    let detail = "";
    try {
      passed = evaluateAssertion(grader.assertion, observedInput);
      detail = passed ? "assertion true" : "assertion false";
      if (!passed) reasons.push(`grader ${grader.id}: assertion false`);
    } catch (error) {
      detail = error.message;
      reasons.push(`grader ${grader.id}: ${error.message}`);
    }
    scores.total_weight += grader.weight;
    if (passed) scores.earned_weight += grader.weight;
    scores.graders.push({
      id: grader.id,
      kind: grader.kind,
      weight: grader.weight,
      passed,
      detail,
    });
  }

  const skipped = caseObject.graders.length - deterministic.length;
  if (skipped > 0) reasons.push(`skipped ${skipped} non-deterministic grader(s) in replay`);
  if (deterministic.length === 0) {
    reasons.push("no deterministic graders could be evaluated in replay");
  } else if (scores.total_weight === 0) {
    reasons.push("no deterministic grader has a positive weight");
  } else if (scores.earned_weight === scores.total_weight) {
    verdict = "PASS";
  }

  return finalize();
}

// ---------------------------------------------------------------------------
// CLI
// ---------------------------------------------------------------------------

export function usage() {
  return [
    "Usage: node tests/agent-evals/harness/run.mjs --mode <record|replay|hybrid|live> --case <id>",
    "  --input <file.json>  observed outcome object (pure-logic replay)",
    "  --reports <dir>      report root (defaults to reports/)",
    "  --help               show this message",
    "",
    "Reads PHOENIX_MODEL_PIN from the environment; never hardcodes endpoints or models.",
  ].join("\n");
}

export function parseArgs(argv) {
  const options = { mode: "replay", caseId: null, inputPath: null, reportsDir: null, help: false };
  const value = (flag, index) => {
    const next = argv[index + 1];
    if (next === undefined || next.startsWith("--")) {
      throw new Error(`${flag} requires a value`);
    }
    return next;
  };
  for (let index = 0; index < argv.length; index += 1) {
    const argument = argv[index];
    if (argument === "--mode") {
      options.mode = value("--mode", index++);
    } else if (argument === "--case") {
      options.caseId = value("--case", index++);
    } else if (argument === "--input") {
      options.inputPath = value("--input", index++);
    } else if (argument === "--reports") {
      options.reportsDir = value("--reports", index++);
    } else if (argument === "--help" || argument === "-h") {
      options.help = true;
    } else {
      throw new Error(`unknown argument: ${argument}`);
    }
  }
  return options;
}

export function main(argv = process.argv.slice(2)) {
  let options;
  try {
    options = parseArgs(argv);
  } catch (error) {
    process.stderr.write(`ERROR: ${error.message}\n${usage()}\n`);
    return 2;
  }
  if (options.help) {
    process.stdout.write(`${usage()}\n`);
    return 0;
  }
  if (!options.caseId) {
    process.stderr.write(`ERROR: --case <id> is required\n${usage()}\n`);
    return 2;
  }

  const preflightErrors = [];
  let input;
  if (options.inputPath !== null) {
    try {
      input = JSON.parse(fs.readFileSync(options.inputPath, "utf8"));
    } catch (error) {
      preflightErrors.push(`invalid --input file ${options.inputPath}: ${error.message}`);
    }
  }

  const result = runCase({
    caseId: options.caseId,
    mode: options.mode,
    input,
    reportsDir: options.reportsDir ?? REPORTS_DIR,
    preflightErrors,
  });
  process.stdout.write(`CASE ${options.caseId} ${result.verdict}\n`);
  for (const reason of result.reasons) process.stderr.write(`  - ${reason}\n`);
  process.stderr.write(`  report: ${result.reportPath}\n`);
  return result.verdict === "PASS" ? 0 : 1;
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  process.exitCode = main();
}
