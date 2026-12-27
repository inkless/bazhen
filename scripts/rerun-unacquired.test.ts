import { describe, expect, it } from "vitest";
import {
  type JobFacts,
  type RunFacts,
  calledWorkflows,
  checksOf,
  decide,
  gateNames,
  isSuperseded,
  mayBeUnacquired,
  mustPass,
  newerRunListed,
  pullMovedOn,
  reportedBy,
  requiredChecks,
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
  required: null,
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

describe("decide, on a pull request's run", () => {
  const reports = new Map([
    ["rust (linux)", [/^rust \(linux, .+\)$/]],
    ["rust (macos)", [/^rust \(macos, .+\)$/]],
  ]);
  const required = new Set(["rust (linux)", "api (ubuntu-24.04)"]);

  it("leaves it when no check the pull request must pass waits on a leg without a runner", () => {
    const verdict = decide(
      run([unacquired("rust (macos, tests 1/3)"), failed("rust (macos)")], { required }),
      GATES,
      reports,
    );

    expect(verdict).toEqual({
      rerun: false,
      why: '"rust (macos, tests 1/3)" never got a runner, and no check a pull request must pass waits on it.',
    });
  });

  it("reruns it for a leg a required check reports, or a required job, though another is optional", () => {
    const verdicts = [
      [unacquired("rust (linux, tests 2/3)"), unacquired("rust (macos, gates)")],
      [unacquired("api (ubuntu-24.04)")],
    ].map((jobs) => decide(run([...jobs, failed("rust (macos)")], { required }), GATES, reports));

    expect(verdicts.map((verdict) => verdict.rerun)).toEqual([true, true]);
  });

  it("counts every job of a run that isn't a pull request's", () => {
    const verdict = decide(
      run([unacquired("rust (macos, tests 1/3)"), failed("rust (macos)")]),
      GATES,
      reports,
    );

    expect(verdict.rerun).toBe(true);
  });
});

describe("reportedBy", () => {
  it("gives each check that reports others the names its needed jobs' runs take", () => {
    const workflow = [
      "jobs:",
      "  rust-macos:",
      "    name: rust (macos, ${{ matrix.leg }})",
      "  e2e-shard:",
      "    name: e2e (${{ matrix.shard }}/2)",
      "  rust-macos-passed:",
      "    name: rust (macos)",
      "    needs: rust-macos",
      "    if: ${{ !cancelled() }}",
      "  e2e:",
      "    needs: [e2e-shard, rust-macos]",
      "    if: ${{ !cancelled() }}",
    ].join("\n");
    const reports = reportedBy(workflow);
    const reporting = (name: string) =>
      [...reports].filter(([, names]) => names.some((n) => n.test(name))).map(([gate]) => gate);

    expect([
      reporting("rust (macos, tests 1/3)"),
      reporting("e2e (2/2)"),
      reporting("rust (macos)"),
      reporting("rust (linux, gates)"),
    ]).toEqual([["rust (macos)", "e2e"], ["e2e"], [], []]);
  });
});

describe("a workflow another calls", () => {
  const caller = [
    "jobs:",
    "  e2e:",
    "    needs: e2e-shard",
    "    if: ${{ !cancelled() }}",
    "  macos:",
    "    if: github.event_name != 'pull_request'",
    "    uses: ./.github/workflows/macos.yml",
    "  named:",
    "    name: Lint",
    "    uses: ./.github/workflows/lint.yml",
    "  remote:",
    "    uses: octo/tools/.github/workflows/x.yml@v1",
    "  steps-only:",
    "    steps:",
    "      - uses: ./.github/workflows/not-a-job.yml",
  ].join("\n");
  const called = [
    "jobs:",
    "  rust-macos:",
    "    name: rust (macos, ${{ matrix.leg }})",
    "  rust-macos-passed:",
    "    name: rust (macos)",
    "    needs: rust-macos",
    "    if: ${{ !cancelled() }}",
  ].join("\n");

  it("is found by the jobs that call it, each with the name GitHub puts before its jobs' names", () => {
    expect([...calledWorkflows(caller)]).toEqual([
      ["macos / ", ".github/workflows/macos.yml"],
      ["Lint / ", ".github/workflows/lint.yml"],
    ]);
  });

  const files: Record<string, string> = {
    ".github/workflows/ci.yml": caller,
    ".github/workflows/macos.yml": called,
    ".github/workflows/lint.yml": "jobs:\n  lint:\n    runs-on: ubuntu-latest\n",
  };
  const read = (path: string) => files[path] ?? "";

  it("reports its gates and their legs under the calling job's name", () => {
    const { gates, reports } = checksOf(".github/workflows/ci.yml", read);
    const reporting = (name: string) =>
      [...reports].filter(([, names]) => names.some((n) => n.test(name))).map(([gate]) => gate);

    expect([...gates]).toEqual(["e2e", "macos / rust (macos)"]);
    expect([
      reporting("macos / rust (macos, tests 1/3)"),
      reporting("rust (macos, tests 1/3)"),
    ]).toEqual([["macos / rust (macos)"], []]);
  });

  it("reruns a run whose called legs got no runner, though their gate failed", () => {
    const { gates } = checksOf(".github/workflows/ci.yml", read);
    const verdict = decide(
      run([unacquired("macos / rust (macos, gates)"), failed("macos / rust (macos)")]),
      gates,
    );

    expect(verdict.rerun).toBe(true);
  });
});

describe("requiredChecks", () => {
  it("names the status checks a branch's rules require, and no other rule's", () => {
    const rules = [
      { type: "deletion" },
      {
        type: "required_status_checks",
        parameters: { required_status_checks: [{ context: "rust (linux)" }, { context: "e2e" }] },
      },
    ];

    expect(requiredChecks(rules)).toEqual(new Set(["rust (linux)", "e2e"]));
  });

  it("knows of none when no rule requires checks, as they may be required elsewhere", () => {
    expect(requiredChecks([{ type: "deletion" }])).toBeNull();
  });
});

/** An API that answers the paths it is given, and fails any other as GitHub's limit would. */
const answering =
  (answers: Record<string, unknown>) =>
  async (path: string): Promise<unknown> => {
    if (path in answers) return answers[path];
    throw new Error(`GET ${path}: 403 secondary rate limit`);
  };

describe("mustPass", () => {
  const pull = { event: "pull_request", pull: 7 };
  const base = { base: { ref: "main" } };

  it("reads what a pull request's base requires", async () => {
    const rules = [
      {
        type: "required_status_checks",
        parameters: { required_status_checks: [{ context: "e2e" }] },
      },
    ];
    const api = answering({ "pulls/7": base, "rules/branches/main": rules });

    expect(await mustPass(api, pull)).toEqual(new Set(["e2e"]));
  });

  it("counts every job when the base's rules can't be read", async () => {
    expect(await mustPass(answering({ "pulls/7": base }), pull)).toBeNull();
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

/** An API that lists run `id` as the newest of a branch, whichever event it is asked about. */
const newest = (id: number) => {
  const listed = { workflow_runs: [{ id }] };
  return answering({
    "actions/workflows/9/runs?branch=main&event=push&per_page=1": listed,
    "actions/workflows/9/runs?branch=main&event=schedule&per_page=1": listed,
  });
};

describe("isSuperseded", () => {
  const push = { event: "push", branch: "main", workflow: 9, headSha: "abc", pull: undefined };

  it("leaves a push run once a newer push of its branch has one, which a rerun would cancel", async () => {
    expect(await isSuperseded(newest(12), "11", push)).toBe(true);
  });

  it("holds the newest push run of a branch current", async () => {
    expect(await isSuperseded(newest(11), "11", push)).toBe(false);
  });

  it("holds a nightly run current whatever was pushed since, as no push shares its group", async () => {
    expect(await isSuperseded(newest(12), "11", { ...push, event: "schedule" })).toBe(false);
  });
});
