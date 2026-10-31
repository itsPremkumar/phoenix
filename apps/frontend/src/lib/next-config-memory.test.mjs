import assert from "node:assert/strict";
import test from "node:test";
import { PHASE_PRODUCTION_BUILD } from "next/constants.js";
import nextConfig from "../../next.config.mjs";

test("low-memory production builds bound workers without disabling validation", () => {
  const before = process.env.PHOENIX_LOW_MEMORY;
  process.env.PHOENIX_LOW_MEMORY = "1";
  try {
    const config = nextConfig(PHASE_PRODUCTION_BUILD);
    assert.equal(config.experimental.cpus, 1);
    assert.equal(config.experimental.webpackBuildWorker, true);
    assert.equal(config.experimental.webpackMemoryOptimizations, true);
    assert.equal(config.experimental.parallelServerCompiles, false);
    assert.equal(config.experimental.parallelServerBuildTraces, false);
    assert.notEqual(config.typescript?.ignoreBuildErrors, true);
    assert.notEqual(config.eslint?.ignoreDuringBuilds, true);
    assert.equal(config.distDir, ".next");
  } finally {
    if (before === undefined) delete process.env.PHOENIX_LOW_MEMORY;
    else process.env.PHOENIX_LOW_MEMORY = before;
  }
});
