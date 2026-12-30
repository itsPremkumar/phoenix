import { join } from "node:path";
import { startIsolatedRuntime } from "../../../scripts/isolated-runtime.mjs";

export default async function globalSetup() {
  // Never accept an arbitrary base URL or reuse a globally running backend.
  // The controller refuses ordinary .next artifacts and creates fresh data/ports.
  const fixture = await startIsolatedRuntime();
  process.env.PHOENIX_E2E_FIXTURE_PATH = join(fixture.receipt.directory, "fixture.json");
  return async () => {
    await fixture.close();
  };
}
