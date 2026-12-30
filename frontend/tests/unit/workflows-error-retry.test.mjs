// workflows-error-retry.test.mjs — UX3-5: "Try again" must retry the failed
// action, not merely clear the message.
//
// Why source pins: no harness in this repo loads `WorkflowsSection.tsx` (see
// `workflows-runs-list-honesty.test.mjs`); the retry wiring lives inside the
// component's catch blocks. The pin asserts the wiring that makes the button
// truthful: the message and its retry are set and cleared together, and the
// retry re-invokes the exact action that failed.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const section = readFileSync(
  new URL("../../src/components/sections/WorkflowsSection.tsx", import.meta.url),
  "utf8",
);

test("the workflow ErrorBoxes retry the failed action instead of clearing the message", () => {
  // The old wiring: onRetry only dismissed the error.
  assert.doesNotMatch(section, /onRetry=\{\(\) => setDetailError\(null\)\}/);
  assert.doesNotMatch(section, /onRetry=\{\(\) => setActionError\(null\)\}/);
  assert.match(
    section,
    /const \[detailRetry, setDetailRetry\] = useState<\(\(\) => void\) \| null>\(null\)/,
  );
  assert.match(
    section,
    /<ErrorBox message=\{detailError\} onRetry=\{detailRetry \?\? undefined\} \/>/,
  );
  assert.equal(
    (section.match(/onRetry=\{actionRetry \?\? undefined\}/g) ?? []).length,
    2,
    "both the goals and the operations panel must retry",
  );
});

test("the failure helpers store the action that can be retried", () => {
  const retryHelper = section.slice(
    section.indexOf("async function runRetryableAction"),
    section.indexOf("const STATUS_TONES"),
  );
  assert.match(section, /const failDetail = \(e: unknown, retry\?: \(\) => void\) => \{/);
  assert.match(section, /setDetailRetry\(retry \? \(\) => retry : null\)/);
  // Each panel's action uses the same retry contract, which stores the failed
  // thunk and invokes that same thunk when the shared error boundary retries.
  assert.match(retryHelper, /setError\(null\);\s*setRetry\(null\);/);
  assert.match(retryHelper, /catch \(cause\) \{\s*setError\(errMsg\(cause\)\);/);
  assert.match(
    retryHelper,
    /setRetry\(\(\) => \(\) => void runRetryableAction\(action, setError, setRetry\)\)/,
  );
  assert.equal(
    (section.match(/runRetryableAction\(fn, setActionError, setActionRetry\)/g) ?? []).length,
    2,
    "goals and operations route their actions through the shared retry helper",
  );
  assert.match(section, /failDetail\(e, \(\) => void runAct\(fn\)\)/);
  // Direct actions carry their own retry, not a generic reload.
  assert.match(section, /failDetail\(e, \(\) => void onHydrate\(\)\)/);
  assert.match(section, /failDetail\(e, \(\) => void onRegister\(\)\)/);
  assert.match(section, /failDetail\(e, \(\) => void onStartRun\(workflowId\)\)/);
  assert.match(section, /failDetail\(e, \(\) => void onReplan\(runId\)\)/);
  assert.match(section, /failDetail\(e, \(\) => void onCompensate\(runId\)\)/);
});

test("a validation message carries no stale retry", () => {
  for (const message of [
    "Choose the workflow to hydrate.",
    "Please enter a prompt to perceive.",
    "Please enter a prompt to execute.",
  ]) {
    const index = section.indexOf(`setDetailError("${message}")`);
    assert.notEqual(index, -1, `missing the validation message: ${message}`);
    assert.match(
      section.slice(index, index + 200),
      /setDetailRetry\(null\)/,
      `"${message}" must not keep an older action's retry`,
    );
  }
});
