import { describe, expect, it } from "vitest";
import {
  type JobFacts,
  type RunFacts,
  decide,
  gateNames,
  mayBeUnacquired,
  newerRunListed,
  pullMovedOn,
  saysUnacquired,
} from "./rerun-unacquired.ts";

const GATES = new Set(["rust (macos)", "falsify"]);

const passed = (name: string): JobFacts => ({ name, conclusion: "success", notAcquired: false });
const failed = (name: string): JobFacts => ({ name, conclusion: "failure", notAcquired: false });
const unacquired = (name: string): JobFacts => ({
  name,
  conclusion: "cancelled",
  notAcquired: true,
});

const run = (jobs: JobFacts[], over: Partial<RunFacts> = {}): RunFacts => ({
  conclusion: "failure",
  attempt: 1,
  superseded: false,
  jobs,
  ...over,
});

describe("decide", () => {
  it("reruns a run whose only failures are legs without a runner and the gates reporting them", () => {
    const verdict = decide(
      run([
        unacquired("rust (macos, gates)"),
        unacquired("rust (macos, tests 1/3)"),
        passed("rust (macos, tests 2/3)"),
        failed("rust (macos)"),
      ]),
      GATES,
    );

    expect(verdict).toEqual({
      rerun: true,
      why: '"rust (macos, gates)", "rust (macos, tests 1/3)" never got a runner.',
    });
  });

  it("leaves a run where a job also failed on a runner, so the rerun can't retry a real failure", () => {
    const verdict = decide(
      run([
        unacquired("rust (macos, gates)"),
        failed("api (ubuntu-latest)"),
        failed("rust (macos)"),
      ]),
      GATES,
    );

    expect(verdict.rerun).toBe(false);
    expect(verdict.why).toMatch(/^"api \(ubuntu-latest\)" failed on a runner/);
  });

  it("leaves a run whose cancelled jobs all had a runner or were cancelled for another reason", () => {
    const superseded: JobFacts = {
      name: "rust (macos, gates)",
      conclusion: "cancelled",
      notAcquired: false,
    };

    expect(decide(run([superseded, failed("rust (macos)")]), GATES)).toEqual({
      rerun: false,
      why: "no job failed for want of a runner.",
    });
  });

  it("leaves a run that didn't fail, a later attempt, and a run a newer one supersedes", () => {
    const jobs = [unacquired("rust (macos, gates)"), failed("rust (macos)")];

    expect(
      [
        decide(run(jobs, { conclusion: "cancelled" }), GATES),
        decide(run(jobs, { attempt: 2 }), GATES),
        decide(run(jobs, { superseded: true }), GATES),
        decide(run(jobs), GATES),
      ].map((verdict) => verdict.rerun),
    ).toEqual([false, false, false, true]);
  });
});

describe("gateNames", () => {
  it("names the jobs that need others and run whatever became of them, by name or else by key", () => {
    const workflow = [
      "jobs:",
      "  rust-macos:",
      "    name: rust (macos, ${{ matrix.leg }})",
      "    runs-on: macos-latest",
      "  rust-macos-passed:",
      "    name: rust (macos)",
      "    needs: rust-macos",
      "    if: ${{ !cancelled() }}",
      "  falsify:",
      "    needs: falsify-half",
      "    if: ${{ !cancelled() && github.event_name == 'pull_request' }}",
      "  late:",
      "    needs: falsify-half",
      "    if: always()",
      "  nothing-to-report:",
      "    needs: falsify-half",
      "    if: ${{ failure() }}",
      "  deploy:",
      "    needs: rust-macos",
      "    if: github.ref == 'refs/heads/main'",
      "  nightly:",
      "    if: always()",
      "    steps:",
      "      - if: always()",
      "        needs: nothing",
    ].join("\n");

    expect([...gateNames(workflow)]).toEqual(["rust (macos)", "falsify", "late"]);
  });
});

describe("the run's names in a verdict", () => {
  it("are quoted, so a name can't start a line of the log that GitHub reads as a command", () => {
    const verdict = decide(
      run([unacquired("leg\n::stop-commands::x"), failed("rust (macos)")]),
      GATES,
    );

    expect(verdict.why).toBe('"leg\\n::stop-commands::x" never got a runner.');
  });
});

describe("mayBeUnacquired", () => {
  it("looks only at a job that failed or was cancelled without a runner", () => {
    expect([
      mayBeUnacquired({ conclusion: "cancelled", runner: null }),
      mayBeUnacquired({ conclusion: "failure", runner: "" }),
      mayBeUnacquired({ conclusion: "cancelled", runner: "GitHub Actions 1000042430" }),
      mayBeUnacquired({ conclusion: "success", runner: null }),
      mayBeUnacquired({ conclusion: null, runner: null }),
    ]).toEqual([true, true, false, false, false]);
  });
});

describe("saysUnacquired", () => {
  const UNACQUIRED_NOTE = {
    annotation_level: "failure",
    message: "The job was not acquired by Runner of type hosted even after multiple attempts",
  };
  const CAPACITY_NOTE = {
    annotation_level: "notice",
    message:
      "Due to capacity constraints, jobs targeting macOS arm64 runners may experience longer queue times.",
  };

  it("finds GitHub's failure annotation for a job no runner took", () => {
    expect(saysUnacquired([CAPACITY_NOTE, UNACQUIRED_NOTE])).toBe(true);
  });

  it("refuses a concurrency cancel, a notice, and a job with no annotations", () => {
    const superseded = {
      annotation_level: "failure",
      message:
        "Canceling since a higher priority waiting request for CI-refs/pull/761/merge exists",
    };
    const asNotice = { ...UNACQUIRED_NOTE, annotation_level: "notice" };

    expect([
      saysUnacquired([CAPACITY_NOTE, superseded]),
      saysUnacquired([asNotice]),
      saysUnacquired([]),
    ]).toEqual([false, false, false]);
  });
});

describe("pullMovedOn", () => {
  it("holds a run current only while its pull request is open at the run's head", () => {
    expect([
      pullMovedOn("abc", { state: "open", head: { sha: "abc" } }),
      pullMovedOn("abc", { state: "open", head: { sha: "def" } }),
      pullMovedOn("abc", { state: "closed", head: { sha: "abc" } }),
      pullMovedOn("abc", {}),
    ]).toEqual([false, true, true, true]);
  });
});

describe("newerRunListed", () => {
  it("holds a run current only when its branch's newest run is that run", () => {
    expect([
      newerRunListed("47368421648", { workflow_runs: [{ id: 47368421648 }] }),
      newerRunListed("47359843982", { workflow_runs: [{ id: 47368421648 }] }),
      newerRunListed("47359843982", { workflow_runs: [] }),
    ]).toEqual([false, true, true]);
  });
});
