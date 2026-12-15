// Reads the CI workflow itself: the e2e job's limit and its test step's are two numbers, since a
// workflow's expressions can't add, and this keeps the first far enough past the second.

import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

import { uploadRoom } from "./e2e-job-limits.ts";

const workflow = readFileSync(new URL("../.github/workflows/ci.yml", import.meta.url), "utf8");

describe("the CI workflow", () => {
  it("keeps the e2e job's limit past its test step's by the upload's minutes", () => {
    expect(uploadRoom(workflow)).toBeUndefined();
  });
});
