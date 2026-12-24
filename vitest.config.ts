import { availableParallelism } from "node:os";
import { defineConfig } from "vitest/config";

// First in every project: the tests start only inside a capped run.
const CAPPED = "tests/support/capped-setup.ts";
// In every project: any test may be a property test.
const SEEDED = "tests/support/fast-check-setup.ts";
// Vitest's default for `vitest run` is a worker for each thread but one, and on a machine with many
// threads the workers' memory together comes near a run's cap.
const WORKERS = Math.min(12, Math.max(1, availableParallelism() - 1));

export default defineConfig({
  test: {
    maxWorkers: WORKERS,
    // Read only when a run asks for coverage, as make coverage-ts does: which lines the small and
    // medium tests run, in coverage/ts, which git ignores. Not under the Rust build's folder: the
    // census of what falsify runs from there reads every path into it.
    coverage: {
      provider: "v8",
      reportsDirectory: "coverage/ts",
      reporter: ["text-summary", "json-summary", "json", "lcov"],
      include: ["packages/*/src/**", "apps/*/src/**", "scripts/**", "tests/support/**"],
      exclude: ["**/*.test.ts", "**/node_modules/**"],
    },
    projects: [
      {
        test: {
          name: "unit",
          include: [
            "packages/*/src/**/*.test.ts",
            "apps/*/src/**/*.test.ts",
            "scripts/*.test.ts",
            "tests/support/*.test.ts",
            "tests/e2e/support/*.test.ts",
          ],
          exclude: ["**/*.medium.test.ts", "**/node_modules/**"],
          globalSetup: [CAPPED],
          setupFiles: [SEEDED],
          env: { BAZHEN_HOME: "/nonexistent/bazhen-unit-tests" },
          // Vitest blanks CSS it isn't told to keep, even imported as ?raw text; the web tokens
          // are tested by reading their text.
          css: { include: [/packages\/web-ui\/src\/.+\.css/] },
        },
      },
      {
        test: {
          name: "medium",
          include: [
            "packages/*/src/**/*.medium.test.ts",
            "apps/*/src/**/*.medium.test.ts",
            "scripts/*.medium.test.ts",
            "tests/support/*.medium.test.ts",
          ],
          exclude: ["**/node_modules/**"],
          globalSetup: [CAPPED, "tests/support/medium-setup.ts"],
          setupFiles: [SEEDED],
          // Cases spawn processes and git; a loaded CI runner stretches one past vitest's 5 s.
          testTimeout: 30_000,
        },
      },
    ],
  },
});
