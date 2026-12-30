import { fileURLToPath } from "node:url";
import { expect, it } from "vitest";
import { installs } from "./test-installs.ts";

it("no install that a test starts looks for a newer Bazhen", () => {
  expect(installs(fileURLToPath(new URL("..", import.meta.url)))).toEqual({
    quiet: [
      "crates/bazhen-daemon-bin/tests/api/support/daemon.rs",
      "tests/archive/try.sh",
      "tests/desktop/real.spec.ts",
      "tests/install/try.ts",
      "tests/packed/trial.ts",
    ],
    wrong: [],
  });
});
