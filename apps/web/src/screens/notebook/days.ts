import type { SearchFile, SearchResult } from "../../subjects/search.ts";
import type { Written } from "../../subjects/written.ts";

/** What was written in a task or a folder on the last day it was written in. */
export interface WrittenIn {
  readonly result: SearchResult;
  /** Pages that call themselves something, web pages first. */
  readonly pages: readonly SearchFile[];
  /** Its other files in a few words: some by name, and how many more. */
  readonly others: string;
}

export interface WrittenDay {
  readonly day: string;
  readonly name: string;
  /** How many it has, drawn or not; null while more of it may follow what is read. */
  readonly count: number | null;
  readonly rows: readonly WrittenIn[];
}

/** The most files a row names that don't say what they are. */
const MOST_NAMED = 4;

const TEXT = /\.(md|html?|txt)$/i;
const WEB = /\.html?$/i;
const PICTURE = /\.(png|jpe?g|webp|gif|svg|avif)$/i;

const counted = (n: number, one: string, many: string) => `${n} ${n === 1 ? one : many}`;

/** What was written in `result` from `day` on, as its row says it. */
function saidOf(result: SearchResult, day: string): WrittenIn {
  const files = result.files.filter(({ modifiedAt }) => modifiedAt >= day);
  // Not all are told, and those that aren't are older than those that are.
  const count = files.length < result.files.length ? files.length : result.fileCount;
  const pages = files.filter(({ says }) => says !== null);
  const plain = files.filter(({ says, path }) => says === null && TEXT.test(path));
  const atTop = plain.filter(({ path }) => !path.includes("/"));
  const named = (plain.length < MOST_NAMED || atTop.length === 0 ? plain : atTop).slice(
    0,
    MOST_NAMED,
  );
  const left = count - pages.length - named.length;
  const pictures = files.filter(({ path }) => PICTURE.test(path)).length;
  const more =
    left === pictures
      ? counted(left, "picture", "pictures")
      : counted(left, "other file", "other files");
  return {
    result,
    pages: pages.toSorted((a, b) => Number(WEB.test(b.path)) - Number(WEB.test(a.path))),
    others: [...named.map(({ path }) => path), ...(left > 0 ? [more] : [])].join(" · "),
  };
}

const NAMED = { weekday: "long", day: "numeric", month: "long" } as const;

/** What the day that began at `day` is called at `now`. */
function nameOf(day: string, now: number): string {
  const at = new Date(day);
  const today = new Date(now);
  const daysOn = (n: number) =>
    new Date(today.getFullYear(), today.getMonth(), today.getDate() + n).getTime();
  if (at.getTime() === daysOn(0)) return "Today";
  if (at.getTime() === daysOn(-1)) return "Yesterday";
  const isOld = at.getFullYear() !== today.getFullYear();
  return at
    .toLocaleDateString("en-GB", { ...NAMED, ...(isOld && { year: "numeric" }) })
    .replace(",", "");
}

const dayOf = (at: string) => new Date(new Date(at).setHours(0, 0, 0, 0)).toISOString();

/** The first `most` of `rows`, the last written first, under their days; `goesOn` when more follow them. */
export function daysOf(
  rows: readonly Written[],
  { now, goesOn, most = rows.length }: { now: number; goesOn: boolean; most?: number },
): readonly WrittenDay[] {
  const dated = rows.flatMap(({ result }) =>
    result.at === null ? [] : [{ result, day: dayOf(result.at) }],
  );
  const days = Map.groupBy(dated, ({ day }) => day);
  const last = goesOn ? dated.at(-1)?.day : undefined;
  const drawn = Map.groupBy(dated.slice(0, most), ({ day }) => day);
  return [...drawn].map(([day, of]) => ({
    day,
    name: nameOf(day, now),
    count: day === last ? null : (days.get(day)?.length ?? null),
    rows: of.map(({ result }) => saidOf(result, day)),
  }));
}
