import { answerOf, foundTask } from "./search.fixture.ts";
import type { Search, SearchResult } from "./search.ts";

/** A time on a day of December, where the tests run. */
export const on = (day: number, hour = 0, minute = 0) =>
  new Date(2026, 11, day, hour, minute).toISOString();

/** How many a page of it has. */
const PAGE = 10;

export type WrittenAt = readonly [n: number, at: string, over?: Partial<SearchResult>];

/** Answers as the daemon lists `written`, each task by the last it has in the time asked for. */
export const listing =
  (written: readonly WrittenAt[], over: Partial<Search> = {}) =>
  (path: string): Search => {
    const { searchParams } = new URL(path, "http://a");
    const { since = "", before = "~", after = "0" } = Object.fromEntries(searchParams);
    const last = new Map<number, SearchResult>();
    for (const [n, at, more] of written.toSorted(([, a], [, b]) => a.localeCompare(b))) {
      if (at >= since && at < before)
        last.set(n, foundTask(n, `Task ${n}`, "text", { ...more, at }));
    }
    const all = [...last.values()].toSorted((a, b) => (b.at ?? "").localeCompare(a.at ?? ""));
    const end = Number(after) + PAGE;
    const { counts } = answerOf(all);
    const next = all.length > end ? String(end) : null;
    return answerOf(all.slice(Number(after), end), { counts, next, ...over });
  };
