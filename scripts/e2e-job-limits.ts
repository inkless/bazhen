import { workflowJobs } from "./workflow-jobs.ts";

/**
 * Minutes the e2e job keeps past its test step's limit, for the upload of the report and traces
 * of a run that hung.
 */
export const UPLOAD_MINUTES = 3;

/** The test step's limit, as the e2e job writes it: `E2E_STEP_MINUTES`, not a number of its own. */
const STEP_LIMIT = /^ {8}timeout-minutes: \$\{\{ fromJSON\(env\.E2E_STEP_MINUTES\) \}\}\s*$/;

/** The test step's deadline, as the e2e job sets it: from `E2E_STEP_MINUTES`. */
const STEP_DEADLINE = /^\s*BZ_E2E_DEADLINE=.*\bE2E_STEP_MINUTES\b/;

/**
 * Why `workflow`, the CI workflow's text, gives its `e2e-shard` job too little time past the test
 * step's `E2E_STEP_MINUTES` for the upload after it, or lets the step take its limit or deadline
 * from anything else; `undefined` when it does neither.
 */
export function uploadRoom(workflow: string): string | undefined {
  const jobs = workflowJobs(workflow);
  const lines = jobs.get("e2e-shard") ?? [];
  if (!jobs.has("e2e-shard")) return "no e2e-shard job in ci.yml";
  const job = lines.map((line) => /^ {4}timeout-minutes: (\d+)\s*$/.exec(line)?.[1]).find(Boolean);
  const step = lines
    .map((line) => /^ {6}E2E_STEP_MINUTES: (\d+)\s*$/.exec(line)?.[1])
    .find(Boolean);
  if (job === undefined || step === undefined) {
    return "the e2e-shard job sets no timeout-minutes or no E2E_STEP_MINUTES";
  }
  if (!lines.some((line) => STEP_LIMIT.test(line))) {
    return "the e2e-shard job's test step doesn't take its timeout-minutes from E2E_STEP_MINUTES";
  }
  if (!lines.some((line) => STEP_DEADLINE.test(line))) {
    return "the e2e-shard job's test step doesn't set BZ_E2E_DEADLINE from E2E_STEP_MINUTES";
  }
  if (Number(job) < Number(step) + UPLOAD_MINUTES) {
    return (
      `the e2e-shard job's ${job} minutes leave the upload less than ${String(UPLOAD_MINUTES)} ` +
      `past its test step's ${step}`
    );
  }
  return undefined;
}
