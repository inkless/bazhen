import { describe, expect, it } from "vitest";
import { type JobFacts, type RunFacts, decide, gateNames } from "./rerun-unacquired.ts";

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
      why: "rust (macos, gates), rust (macos, tests 1/3) never got a runner.",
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
    expect(verdict.why).toMatch(/^api \(ubuntu-latest\) failed on a runner/);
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
      "    if: always()",
      "  falsify:",
      "    needs: falsify-half",
      "    if: always() && github.event_name == 'pull_request'",
      "  deploy:",
      "    needs: rust-macos",
      "    if: github.ref == 'refs/heads/main'",
      "  nightly:",
      "    if: always()",
      "    steps:",
      "      - if: always()",
      "        needs: nothing",
    ].join("\n");

    expect([...gateNames(workflow)]).toEqual(["rust (macos)", "falsify"]);
  });
});
