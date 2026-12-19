import "@testing-library/jest-dom/vitest";
import { cleanup } from "@testing-library/react";
import { afterEach } from "vitest";

// Testing Library only registers its automatic cleanup when the runner
// exposes globals; this config keeps `globals: false`, so register it here.
afterEach(() => {
  cleanup();
});
