import { describe, expect, it } from "vitest";

import { uploadRoom } from "./e2e-job-limits.ts";

const STEP_LIMIT = "timeout-minutes: ${{ fromJSON(env.E2E_STEP_MINUTES) }}";
const STEP_DEADLINE = "BZ_E2E_DEADLINE=$(($(date +%s) + 60 * E2E_STEP_MINUTES))";

/** The e2e job as ci.yml writes it, with a job limit of `jobMinutes` and the step's lines given. */
const workflow = (jobMinutes: number, stepLimit = STEP_LIMIT, deadline = STEP_DEADLINE) =>
  [
    "jobs:",
    "  e2e-shard:",
    `    timeout-minutes: ${String(jobMinutes)}`,
    "    env:",
    "      E2E_STEP_MINUTES: 17",
    "    steps:",
    "      - name: make test-e2e",
    `        ${stepLimit}`,
    "        run: |",
    `          ${deadline}`,
    "",
  ].join("\n");

describe("uploadRoom", () => {
  it("passes a job that keeps the upload's minutes past its test step's limit", () => {
    expect(uploadRoom(workflow(20))).toBeUndefined();
  });

  it("fails a job whose limit leaves the upload less than its minutes", () => {
    expect(uploadRoom(workflow(19))).toBe(
      "the e2e-shard job's 19 minutes leave the upload less than 3 past its test step's 17",
    );
  });

  it("fails a job whose test step has a limit of its own", () => {
    expect(uploadRoom(workflow(20, "timeout-minutes: 19"))).toBe(
      "the e2e-shard job's test step doesn't take its timeout-minutes from E2E_STEP_MINUTES",
    );
  });

  it("fails a job whose test step sets a deadline of its own", () => {
    expect(uploadRoom(workflow(20, STEP_LIMIT, "BZ_E2E_DEADLINE=$(($(date +%s) + 60 * 19))"))).toBe(
      "the e2e-shard job's test step doesn't set BZ_E2E_DEADLINE from E2E_STEP_MINUTES",
    );
  });

  it("says so when the workflow has no e2e job", () => {
    expect(uploadRoom("jobs:\n  e2e:\n    timeout-minutes: 20\n")).toBe(
      "no e2e-shard job in ci.yml",
    );
  });

  it("fails a workflow whose e2e job doesn't set both limits", () => {
    expect(uploadRoom("jobs:\n  e2e-shard:\n    timeout-minutes: 20\n")).toBe(
      "the e2e-shard job sets no timeout-minutes or no E2E_STEP_MINUTES",
    );
  });
});
