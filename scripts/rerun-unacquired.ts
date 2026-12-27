// Reruns a CI or macOS run's failed jobs when one of them never got a runner
// (.github/workflows/rerun-unacquired.yml), but only when nothing else failed except the gates
// reporting it: rerunning failed jobs retries every one of them, and a failure on a runner must
// stay red until a push fixes it. A pull request's run is rerun only for a job a check the branch
// ruleset requires waits on: one that only reports, such as macOS's, merges without it.
//
// Usage: node scripts/rerun-unacquired.ts [--dry-run] <run-id>
// Reads GH_TOKEN and GITHUB_REPOSITORY, and GITHUB_API_URL if set.

import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { isMain } from "./is-main.ts";
import { workflowJobs } from "./workflow-jobs.ts";

export const UNACQUIRED = "The job was not acquired by Runner";

/** The workflows whose runs are rerun, each by its path: rerun-unacquired.yml's `workflows:`. */
export const WORKFLOWS = [".github/workflows/ci.yml", ".github/workflows/macos.yml"];
const FAILED = new Set(["failure", "cancelled", "timed_out"]);
const API_ATTEMPTS = 4;
const API_RETRY_MS = 5000;

export interface JobFacts {
  name: string;
  conclusion: string | null;
  notAcquired: boolean;
}

export interface RunFacts {
  conclusion: string | null;
  attempt: number;
  superseded: boolean;
  jobs: JobFacts[];
  /** The checks a pull request's run must pass to merge, or null where every job counts. */
  required: Set<string> | null;
}

export interface Verdict {
  rerun: boolean;
  why: string;
}

const RUNS_WHATEVER_BECAME = /^(\$\{\{\s*)?(always\(\)|!cancelled\(\))/;

/**
 * The checks of a workflow that only report other jobs' results: those that need another job and
 * run whatever became of it (`if: always()` or `if: ${{ !cancelled() }}`), by the name GitHub
 * shows, `name:` or else the key.
 */
export function gateNames(workflow: string, prefix = ""): Set<string> {
  const names = new Set<string>();
  for (const [key, lines] of workflowJobs(workflow)) {
    const own = (field: string) =>
      lines
        .find((line) => line.startsWith(`    ${field}:`))
        ?.slice(field.length + 5)
        .trim();
    if (own("needs") === undefined || !RUNS_WHATEVER_BECAME.test(own("if") ?? "")) continue;
    names.add(prefix + (own("name") ?? key));
  }
  return names;
}

/** A job's `name:`, or else its key. */
const nameOf = (key: string, lines: string[]): string =>
  lines
    .find((line) => line.startsWith("    name:"))
    ?.slice(10)
    .trim() ?? key;

/** What a job's runs are named, each expression in its name standing for any text. */
function namesOf(key: string, lines: string[], prefix: string): RegExp {
  const escaped = (prefix + nameOf(key, lines))
    .split(/\$\{\{.*?\}\}/)
    .map((part) => part.replace(/[.*+?^$()[\]{}|\\]/g, "\\$&"));
  return new RegExp(`^${escaped.join(".+")}$`);
}

/** Each check of `gateNames`, with what the runs of the jobs it needs are named. */
export function reportedBy(workflow: string, prefix = ""): Map<string, RegExp[]> {
  const jobs = workflowJobs(workflow);
  const gates = gateNames(workflow, prefix);
  const reports = new Map<string, RegExp[]>();
  for (const [key, lines] of jobs) {
    const gate = prefix + nameOf(key, lines);
    if (!gates.has(gate)) continue;
    const needs = (lines.find((line) => line.startsWith("    needs:"))?.slice(10) ?? "")
      .replace(/[[\]]/g, "")
      .split(",")
      .map((need) => need.trim());
    reports.set(
      gate,
      needs.flatMap((need) => {
        const job = jobs.get(need);
        return job === undefined ? [] : [namesOf(need, job, prefix)];
      }),
    );
  }
  return reports;
}

const LOCAL_CALL = /^ {4}uses:\s*\.\/(\.github\/workflows\/[\w.-]+\.ya?ml)\s*$/;

/**
 * The workflows of this repository that a workflow's jobs call, each by the text GitHub puts
 * before the names of its jobs' runs: the calling job's name and " / ".
 */
export function calledWorkflows(workflow: string): Map<string, string> {
  const called = new Map<string, string>();
  for (const [key, lines] of workflowJobs(workflow)) {
    for (const line of lines) {
      const path = LOCAL_CALL.exec(line)?.[1];
      if (path !== undefined) called.set(`${nameOf(key, lines)} / `, path);
    }
  }
  return called;
}

/** The gates of the workflow at `path` and of those it calls, and what each gate reports. */
export function checksOf(
  path: string,
  read: (path: string) => string,
  prefix = "",
): { gates: Set<string>; reports: Map<string, RegExp[]> } {
  const workflow = read(path);
  const gates = gateNames(workflow, prefix);
  const reports = reportedBy(workflow, prefix);
  for (const [caller, called] of calledWorkflows(workflow)) {
    const inner = checksOf(called, read, prefix + caller);
    for (const gate of inner.gates) gates.add(gate);
    for (const [gate, names] of inner.reports) reports.set(gate, names);
  }
  return { gates, reports };
}

const quoted = (jobs: JobFacts[]) => jobs.map((job) => JSON.stringify(job.name)).join(", ");

export function decide(
  run: RunFacts,
  gates: Set<string>,
  reports: Map<string, RegExp[]> = new Map(),
): Verdict {
  if (run.conclusion !== "failure") {
    return {
      rerun: false,
      why: `it ended ${run.conclusion ?? "without a conclusion"}, not failed.`,
    };
  }
  if (run.attempt !== 1) {
    return { rerun: false, why: `attempt ${run.attempt}: only a run's first attempt is rerun.` };
  }
  if (run.superseded) {
    return { rerun: false, why: "a newer run of its branch supersedes it." };
  }
  const failed = run.jobs.filter((job) => job.conclusion !== null && FAILED.has(job.conclusion));
  const unacquired = failed.filter((job) => job.notAcquired);
  if (unacquired.length === 0) {
    return { rerun: false, why: "no job failed for want of a runner." };
  }
  const own = failed.filter((job) => !job.notAcquired && !gates.has(job.name));
  if (own.length > 0) {
    return {
      rerun: false,
      why:
        `${quoted(own)} failed on a runner, and a rerun of the failed jobs would retry it too; ` +
        `${quoted(unacquired)} never got a runner, and the next push runs it.`,
    };
  }
  const { required } = run;
  if (
    required !== null &&
    !unacquired.some(
      (job) =>
        required.has(job.name) ||
        [...reports].some(
          ([gate, names]) => required.has(gate) && names.some((name) => name.test(job.name)),
        ),
    )
  ) {
    return {
      rerun: false,
      why: `${quoted(unacquired)} never got a runner, and no check a pull request must pass waits on it.`,
    };
  }
  return { rerun: true, why: `${quoted(unacquired)} never got a runner.` };
}

interface ApiRun {
  path: string;
  status: string;
  conclusion: string | null;
  event: string;
  attempt: number;
  workflow: number;
  branch: string | null;
  headSha: string;
  pull: number | undefined;
}

export interface ApiJob {
  id: number;
  name: string;
  conclusion: string | null;
  runner: string | null;
}

const at = (value: unknown, key: string | number): unknown =>
  typeof value === "object" && value !== null ? Reflect.get(value, key) : undefined;

function text(value: unknown, what: string): string {
  if (typeof value !== "string") throw new Error(`GitHub gave no ${what}`);
  return value;
}

function textOrNull(value: unknown, what: string): string | null {
  return value === null || value === undefined ? null : text(value, what);
}

function count(value: unknown, what: string): number {
  if (typeof value !== "number") throw new Error(`GitHub gave no ${what}`);
  return value;
}

function list(value: unknown, what: string): unknown[] {
  if (!Array.isArray(value)) throw new Error(`GitHub gave no ${what}`);
  return value;
}

function github(token: string, repo: string) {
  const base = `${process.env.GITHUB_API_URL ?? "https://api.github.com"}/repos/${repo}`;
  return async (path: string, method = "GET"): Promise<unknown> => {
    let response: Response;
    for (let attempt = 1; ; attempt++) {
      response = await fetch(`${base}/${path}`, {
        method,
        headers: {
          accept: "application/vnd.github+json",
          authorization: `Bearer ${token}`,
          "x-github-api-version": "2022-11-28",
        },
      });
      if (response.status < 500 || attempt === API_ATTEMPTS) break;
      await new Promise((resolve) => setTimeout(resolve, API_RETRY_MS * attempt));
    }
    if (!response.ok) {
      throw new Error(`${method} ${path}: ${response.status} ${await response.text()}`);
    }
    return response.status === 204 ? undefined : await response.json();
  };
}

type Api = ReturnType<typeof github>;

async function readRun(api: Api, id: string): Promise<ApiRun> {
  const run = await api(`actions/runs/${id}`);
  return {
    path: text(at(run, "path"), "run path"),
    status: text(at(run, "status"), "run status"),
    conclusion: textOrNull(at(run, "conclusion"), "run conclusion"),
    event: text(at(run, "event"), "run event"),
    attempt: count(at(run, "run_attempt"), "run attempt"),
    workflow: count(at(run, "workflow_id"), "run workflow"),
    branch: textOrNull(at(run, "head_branch"), "run branch"),
    headSha: text(at(run, "head_sha"), "run head"),
    pull: pullNumber(at(at(run, "pull_requests"), 0)),
  };
}

async function readJobs(api: Api, id: string, attempt: number): Promise<ApiJob[]> {
  const jobs: ApiJob[] = [];
  for (let page = 1; ; page++) {
    const batch = await api(
      `actions/runs/${id}/attempts/${attempt}/jobs?per_page=100&page=${page}`,
    );
    const listed = list(at(batch, "jobs"), "jobs");
    for (const job of listed) {
      jobs.push({
        id: count(at(job, "id"), "job id"),
        name: text(at(job, "name"), "job name"),
        conclusion: textOrNull(at(job, "conclusion"), "job conclusion"),
        runner: textOrNull(at(job, "runner_name"), "job runner"),
      });
    }
    if (listed.length === 0 || jobs.length >= count(at(batch, "total_count"), "job count")) {
      return jobs;
    }
  }
}

function pullNumber(pull: unknown): number | undefined {
  const number = at(pull, "number");
  return typeof number === "number" ? number : undefined;
}

/** Whether a job might be one GitHub never served, which only its annotations can tell. */
export function mayBeUnacquired(job: Pick<ApiJob, "conclusion" | "runner">): boolean {
  return !job.runner && job.conclusion !== null && FAILED.has(job.conclusion);
}

/** Whether a job's check-run annotations, as the API lists them, say it never got a runner. */
export function saysUnacquired(annotations: unknown): boolean {
  return list(annotations, "annotations").some(
    (note) =>
      at(note, "annotation_level") === "failure" &&
      String(at(note, "message")).includes(UNACQUIRED),
  );
}

/** Whether a pull request, as the API gives it, has moved on from the run of `headSha`. */
export function pullMovedOn(headSha: string, pull: unknown): boolean {
  return at(pull, "state") !== "open" || at(at(pull, "head"), "sha") !== headSha;
}

/** Whether the newest of a branch's runs, as the API lists them, is another run than `id`. */
export function newerRunListed(id: string, runs: unknown): boolean {
  return String(at(at(at(runs, "workflow_runs"), 0), "id")) !== id;
}

/** Whether a rerun of the run would be stale, or, a push's run joining its branch's concurrency
 * group, would cancel the newer push's run waiting there. */
export async function isSuperseded(
  api: Api,
  id: string,
  run: Pick<ApiRun, "event" | "pull" | "branch" | "headSha" | "workflow">,
): Promise<boolean> {
  if (run.event !== "pull_request" && run.event !== "push") return false;
  if (run.event === "pull_request" && run.pull !== undefined) {
    return pullMovedOn(run.headSha, await api(`pulls/${run.pull}`));
  }
  // A fork's pull request is missing from its run, so the run is found by its branch's name.
  if (run.branch === null) return true;
  const query = new URLSearchParams({ branch: run.branch, event: run.event, per_page: "1" });
  return newerRunListed(id, await api(`actions/workflows/${run.workflow}/runs?${query}`));
}

async function notAcquired(api: Api, job: ApiJob): Promise<boolean> {
  return mayBeUnacquired(job) && saysUnacquired(await api(`check-runs/${job.id}/annotations`));
}

/** The status checks the rules of a branch, as the API lists them, require; null when they hold no
 * rule that requires checks, as then the checks may be required where this list doesn't show. */
export function requiredChecks(rules: unknown): Set<string> | null {
  let checks: Set<string> | null = null;
  for (const rule of list(rules, "rules")) {
    if (at(rule, "type") !== "required_status_checks") continue;
    checks ??= new Set();
    for (const check of list(at(at(rule, "parameters"), "required_status_checks"), "checks")) {
      checks.add(text(at(check, "context"), "check context"));
    }
  }
  return checks;
}

/** What a pull request's run must pass to merge; null, so every job counts, for any other run, a
 * fork's, whose base the run doesn't say, or one whose base's rules can't be read. */
export async function mustPass(
  api: Api,
  run: Pick<ApiRun, "event" | "pull">,
): Promise<Set<string> | null> {
  if (run.event !== "pull_request" || run.pull === undefined) return null;
  try {
    const base = text(at(at(await api(`pulls/${run.pull}`), "base"), "ref"), "pull request base");
    return requiredChecks(await api(`rules/branches/${encodeURIComponent(base)}`));
  } catch (error) {
    console.log(`the base's required checks are unknown, so every job counts: ${String(error)}`);
    return null;
  }
}

async function facts(api: Api, id: string, run: ApiRun): Promise<RunFacts> {
  const jobs = await readJobs(api, id, run.attempt);
  return {
    conclusion: run.conclusion,
    attempt: run.attempt,
    superseded: await isSuperseded(api, id, run),
    required: await mustPass(api, run),
    jobs: await Promise.all(
      jobs.map(async (job) => ({
        name: job.name,
        conclusion: job.conclusion,
        notAcquired: await notAcquired(api, job),
      })),
    ),
  };
}

const readRepoFile = (path: string) =>
  readFileSync(fileURLToPath(new URL(`../${path}`, import.meta.url)), "utf8");

async function main(args: string[]): Promise<number> {
  const dryRun = args[0] === "--dry-run";
  const id = dryRun ? args[1] : args[0];
  const token = process.env.GH_TOKEN;
  const repo = process.env.GITHUB_REPOSITORY;
  if (id === undefined || !/^\d+$/.test(id) || !token || !repo) {
    console.error(
      "usage: node scripts/rerun-unacquired.ts [--dry-run] <run-id>, " +
        "with GH_TOKEN and GITHUB_REPOSITORY set",
    );
    return 2;
  }
  const api = github(token, repo);
  const run = await readRun(api, id);
  if (!WORKFLOWS.includes(run.path) || run.status !== "completed") {
    console.log(`run ${id}: not a completed run of ${WORKFLOWS.join(" or ")}; nothing to do.`);
    return 0;
  }
  const { gates, reports } = checksOf(run.path, readRepoFile);
  const verdict = decide(await facts(api, id, run), gates, reports);
  console.log(`run ${id}: ${verdict.rerun ? "rerun" : "leave"}: ${verdict.why}`);
  if (verdict.rerun && !dryRun) await api(`actions/runs/${id}/rerun-failed-jobs`, "POST");
  return 0;
}

if (isMain(import.meta)) process.exit(await main(process.argv.slice(2)));
