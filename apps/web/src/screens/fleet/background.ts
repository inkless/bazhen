import type { AgentListRow, BackgroundItem } from "@bazhen/protocol/web";

/** How much an agent has in the background, as the fleet view's row says it. */
export type BackgroundCount = NonNullable<AgentListRow["background"]>;

type Kind = BackgroundItem["kind"];

/** Each kind as a person reads it. */
export const KINDS: Readonly<Record<Kind, string>> = {
  shell: "shell",
  monitor: "monitor",
  subagent: "subagent",
  workflow: "workflow",
  other: "task",
  job: "job",
};

/** The order they are counted in: what runs, then what waits. */
const ORDER: readonly Kind[] = ["shell", "monitor", "subagent", "workflow", "other", "job"];

/** Its number and its word never part at the end of a row. */
const some = (n: number, what: string) => `${n}\u00a0${what}${n === 1 ? "" : "s"}`;

const TIME: Intl.DateTimeFormatOptions = { hour: "numeric", minute: "2-digit" };

const isToday = (due: Date, now: number) => due.toDateString() === new Date(now).toDateString();

/** How the day of `due` is said at `now`: by its weekday while that names one day alone. */
const dayOf = (due: Date, now: number): Intl.DateTimeFormatOptions =>
  due.getTime() - now < 6 * 86_400_000 ? { weekday: "short" } : { month: "short", day: "numeric" };

/** When something is due, for a person at `now`: its time by their clock, and its day unless it is today. */
export function dueAt(at: string, now: number): string {
  const due = new Date(at);
  const day = isToday(due, now) ? {} : dayOf(due, now);
  return new Intl.DateTimeFormat(undefined, { ...day, ...TIME }).format(due);
}

/** The same where there is little room, to follow a word: another day's without the time. */
function dueInShort(at: string, now: number): string {
  const due = new Date(at);
  if (isToday(due, now)) return `at ${dueAt(at, now)}`;
  return `on ${new Intl.DateTimeFormat(undefined, dayOf(due, now)).format(due)}`;
}

const jobs = (n: number, next: string | null, now: number) => {
  if (next === null) return some(n, "job");
  return `${some(n, "job")}${n === 1 ? "" : ", next"} at ${dueAt(next, now)}`;
};

/**
 * What an agent whose line says `word` has in the background that may set it going again, to follow
 * that word: only an idle one's, as one at work goes on by itself. Jobs are left out beside what
 * runs. "" for nothing.
 */
export function leftRunning(left: BackgroundCount | null, word: string, now: number): string {
  if (left === null || word !== "idle") return "";
  const { running, kind, nextJobAt } = left;
  if (running === 0) {
    if (nextJobAt === null) return `, ${some(left.jobs, "job")}`;
    return `, ${left.jobs === 1 ? "job" : "next job"} ${dueInShort(nextJobAt, now)}`;
  }
  if (kind === null || kind === "other") return `, ${running} running`;
  return `, ${some(running, KINDS[kind])} running`;
}

/** All of `items` in one line: each kind by its count, and when the first job is due. */
export function inShort(items: readonly BackgroundItem[], now: number): string {
  return ORDER.flatMap((kind) => {
    const of = items.filter((item) => item.kind === kind);
    if (of.length === 0) return [];
    if (kind !== "job") return [some(of.length, KINDS[kind])];
    const [next] = of.flatMap(({ nextAt }) => nextAt ?? []).toSorted();
    return [jobs(of.length, next ?? null, now)];
  }).join(", ");
}
