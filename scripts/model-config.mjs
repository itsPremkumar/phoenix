#!/usr/bin/env node
/**
 * Compatibility shim for one release. Canonical home:
 * scripts/model-config/model-config.mjs.
 *
 * The real entry executes on import and reads process.argv itself.
 */
import "./model-config/model-config.mjs";
