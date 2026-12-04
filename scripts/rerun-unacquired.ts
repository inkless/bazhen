// Reruns a CI run's failed jobs when one of them never got a runner
// (.github/workflows/rerun-unacquired.yml), but only when nothing else failed except the gates
// reporting it: rerunning failed jobs retries every one of them, and a failure on a runner must
// stay red until a push fixes it.
//
// Usage: node scripts/rerun-unacquired.ts [--dry-run] <run-id>
// Reads GH_TOKEN and GITHUB_REPOSITORY, and GITHUB_API_URL if set.

import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { isMain } from "./is-main.ts";
import { workflowJobs } from "./workflow-jobs.ts";

export const UNACQUIRED = "The job was not acquired by Runner";

const CI_PATH = ".github/workflows/ci.yml";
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
}

export interface Verdict {
  rerun: boolean;
  why: string;
}

/**
 * The checks of a workflow that only report other jobs' results: those that need another job and
 * run whatever became of it (`if: always()`), by the name GitHub shows, `name:` or else the key.
 */
export function gateNames(workflow: string): Set<string> {
  const names = new Set<string>();
  for (const [key, lines] of workflowJobs(workflow)) {
    const own = (field: string) =>
      lines
        .find((line) => line.startsWith(`    ${field}:`))
        ?.slice(field.length + 5)
        .trim();
    if (own("needs") === undefined || !own("if")?.startsWith("always()")) continue;
    names.add(own("name") ?? key);
  }
  return names;
}

export function decide(run: RunFacts, gates: Set<string>): Verdict {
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
  const unacquired = failed.filter((job) => job.notAcquired).map((job) => job.name);
  if (unacquired.length === 0) {
    return { rerun: false, why: "no job failed for want of a runner." };
  }
  const own = failed.filter((job) => !job.notAcquired && !gates.has(job.name)).map((j) => j.name);
  if (own.length > 0) {
    return {
      rerun: false,
      why:
        `${own.join(", ")} failed on a runner, and a rerun of the failed jobs would retry it too; ` +
        `${unacquired.join(", ")} never got a runner, and the next push runs it.`,
    };
  }
  return { rerun: true, why: `${unacquired.join(", ")} never got a runner.` };
}

interface ApiRun {
  path: string;
  status: string;
  conclusion: string | null;
  event: string;
  attempt: number;
  workflow: number;
  branch: string | null;
}

interface ApiJob {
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

async function superseded(api: Api, id: string, run: ApiRun): Promise<boolean> {
  if (run.event !== "pull_request" || run.branch === null) return false;
  const query = new URLSearchParams({ branch: run.branch, event: "pull_request", per_page: "1" });
  const newest = await api(`actions/workflows/${run.workflow}/runs?${query}`);
  return String(at(at(at(newest, "workflow_runs"), 0), "id")) !== id;
}

async function notAcquired(api: Api, job: ApiJob): Promise<boolean> {
  if (job.runner || job.conclusion === null || !FAILED.has(job.conclusion)) return false;
  const notes = list(await api(`check-runs/${job.id}/annotations`), "annotations");
  return notes.some(
    (note) =>
      at(note, "annotation_level") === "failure" &&
      String(at(note, "message")).includes(UNACQUIRED),
  );
}

async function facts(api: Api, id: string, run: ApiRun): Promise<RunFacts> {
  const jobs = await readJobs(api, id, run.attempt);
  return {
    conclusion: run.conclusion,
    attempt: run.attempt,
    superseded: await superseded(api, id, run),
    jobs: await Promise.all(
      jobs.map(async (job) => ({
        name: job.name,
        conclusion: job.conclusion,
        notAcquired: await notAcquired(api, job),
      })),
    ),
  };
}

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
  if (run.path !== CI_PATH || run.status !== "completed") {
    console.log(`run ${id}: not a completed run of ${CI_PATH}; nothing to do.`);
    return 0;
  }
  const ci = readFileSync(fileURLToPath(new URL(`../${CI_PATH}`, import.meta.url)), "utf8");
  const verdict = decide(await facts(api, id, run), gateNames(ci));
  console.log(`run ${id}: ${verdict.rerun ? "rerun" : "leave"}: ${verdict.why}`);
  if (verdict.rerun && !dryRun) await api(`actions/runs/${id}/rerun-failed-jobs`, "POST");
  return 0;
}

if (isMain(import.meta)) process.exit(await main(process.argv.slice(2)));
