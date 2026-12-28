import { fileURLToPath } from "node:url";
import { defineConfig } from "vitest/config";

/** The desktop app's line to another computer, over real ssh to a real Bazhen: `make test-computers`. */
export default defineConfig({
  test: {
    root: fileURLToPath(new URL("../..", import.meta.url)),
    include: ["tests/computers/*.spec.ts"],
    globalSetup: ["tests/support/capped-setup.ts"],
    // There is one other computer, and its Bazhen is started and stopped.
    fileParallelism: false,
    testTimeout: 90_000,
    hookTimeout: 90_000,
  },
});
