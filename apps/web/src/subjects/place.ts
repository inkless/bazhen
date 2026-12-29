import type { NamedFile } from "./notebook.ts";

/**
 * How well a file fits the place that was typed, the best first: it is that place; it is once more is
 * typed, or by its path alone, which is in no one folder; or some names on the way are typed by their starts alone, its folder's own not among them,
 * or among them.
 */
export type Fit = 0 | 1 | 2 | 3;

const WHOLE = 0;
const BEGUN = 1;

/** `name` as one is compared with another: in either case, and without its dashes, underscores and dots. */
export function plain(name: string): string {
  const low = name.toLowerCase();
  // One of nothing else, as `..`, would be the start of every other.
  return low.replaceAll(/[-_.]/g, "") || low;
}

/** `name` as `plain` has it, and without its spaces. */
export const bare = (name: string): string => plain(name.replaceAll(/\s+/g, ""));

/** The words of a name, between its dashes, underscores, dots and spaces. */
const partsIn = (name: string): readonly string[] =>
  name
    .toLowerCase()
    .split(/[-_.\s]+/)
    .filter(Boolean);

/** How well a name fits what was typed, the best first: it is all of it; it begins so; or it has it further in. */
export type NameFit = 0 | 1 | 2;

/**
 * How well each name asked about fits what is `typed`, as `bare` has both: `lk214` is all of `LK-214`.
 * Several words may also each be the start of a part of it, in any order, as `lead lk` of `LK-lead`.
 * Undefined for one that doesn't fit, and for every one while nothing is typed.
 */
export function namedBy(typed: string): (name: string) => NameFit | undefined {
  const wanted = bare(typed);
  const literal = typed.trim().toLowerCase();
  const words = partsIn(typed);
  return (name) => {
    if (wanted === "") return undefined;
    const whole = bare(name);
    if (whole === wanted) return 0;
    if (whole.startsWith(wanted)) return 1;
    if (whole.includes(wanted) || name.toLowerCase().includes(literal)) return 2;
    const parts = partsIn(name);
    const isOfStarts =
      words.length > 0 && words.every((word) => parts.some((part) => part.startsWith(word)));
    return isOfStarts ? 2 : undefined;
  };
}

/**
 * Those of `items` found by their name, the best fit first, and then those that have what is typed,
 * letter for letter, in one of their `others`. Those that fit alike keep the order they came in, as
 * all do while nothing is typed.
 */
export function foundByName<T>(
  items: readonly T[],
  typed: string,
  nameOf: (item: T) => string,
  others: (item: T) => readonly (string | null | undefined)[] = () => [],
): readonly T[] {
  const wanted = typed.trim().toLowerCase();
  if (wanted === "") return items;
  const fits = namedBy(typed);
  const isIn = (text: string | null | undefined) => text?.toLowerCase().includes(wanted) === true;
  const found = items.flatMap((item) => {
    const fit = fits(nameOf(item)) ?? (others(item).some(isIn) ? 3 : undefined);
    return fit === undefined ? [] : [{ item, fit }];
  });
  return found.toSorted((a, b) => a.fit - b.fit).map(({ item }) => item);
}

function partsOf(path: string): readonly string[] {
  // All at once, as every file of the notebook may be asked about at each key typed.
  const parts = path.toLowerCase().replaceAll(/[-_.]/g, "").split("/");
  if (!parts.includes("")) return parts;
  return path
    .split("/")
    .filter((part) => part !== "")
    .map(plain);
}

const areSame = (some: readonly string[], others: readonly string[]) =>
  some.every((part, i) => part === others[i]);

const areStarts = (some: readonly string[], others: readonly string[]) =>
  some.every((part, i) => others[i]?.startsWith(part) === true);

/**
 * Whether `typed` leads to the folder at `dir`: by the end of its place, "shortened" where one of its
 * names is typed by its start alone; or by all of it with what is above the notebook on the disk.
 */
function leadsTo(typed: readonly string[], dir: readonly string[]): "whole" | "shortened" | null {
  const above = typed.length - dir.length;
  if (dir.length === 0) return null;
  if (above <= 0) {
    const end = dir.slice(-typed.length);
    return areSame(typed, end) ? "whole" : areStarts(typed, end) ? "shortened" : null;
  }
  // The tasks in no project have a folder of the name that each project's have.
  const isOfProject = dir[0] === "tasks" && typed[above - 2] === "projects";
  return areSame(dir, typed.slice(above)) && !isOfProject ? "whole" : null;
}

/** What is typed below a folder, and whether the way there is typed whole. */
type Way = { readonly rest: readonly string[]; readonly isWhole: boolean };

type Folder = {
  readonly ways: readonly Way[];
  /** The words that are names on the way to it. */
  readonly named: readonly string[];
  /** Its own name. */
  readonly last: string | undefined;
};

function fitOf({ rest, isWhole }: Way, path: readonly string[]): Fit | undefined {
  if (!areStarts(rest, path)) return undefined;
  if (!isWhole) return 3;
  if (!areSame(rest.slice(0, -1), path)) return 2;
  return rest.length === path.length && areSame(rest, path) ? WHOLE : BEGUN;
}

/**
 * How well each file asked about fits the place `query` says; undefined for one that doesn't. A place
 * is typed from a folder's name on, or from further up, to the disk's own top: `LK-214/plan.md`. Each
 * name in it may be typed by its start. Or it is a task's short id or a folder's name as one word, with
 * the others in the file's path. What names no folder, as `pictures/index.html`, is a place in each that
 * has it; a folder alone is none.
 */
export function placedBy(query: string): (file: NamedFile) => Fit | undefined {
  const typed = partsOf(query.trim());
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  /** What of the query is of each folder, as most files share theirs. */
  const folders = new Map<string, Folder>();
  const folderAt = (dir: string, task: string | null) => {
    const known = folders.get(dir);
    if (known !== undefined) return known;
    const own = partsOf(dir);
    const isOwn = task === null || own.at(-1) === plain(task);
    const also = isOwn ? [] : ["tasks", plain(task)];
    const ways = [own, also].flatMap((one) =>
      typed.slice(1).flatMap((_, i) => {
        const led = leadsTo(typed.slice(0, i + 1), one);
        return led === null ? [] : [{ rest: typed.slice(i + 1), isWhole: led === "whole" }];
      }),
    );
    const names = [...own, ...also];
    const named = words.filter((word) => names.includes(plain(word)));
    const folder = { ways, named, last: names.at(-1) };
    folders.set(dir, folder);
    return folder;
  };
  const byWords = (path: string, { named, last }: Folder): Fit | undefined => {
    if (named.length === 0) return undefined;
    const others = words.filter((word) => !path.includes(word));
    if (others.length === 0 || others.length === words.length) return undefined;
    if (!others.every((word) => named.includes(word))) return undefined;
    const [own, ...more] = words.filter((word) => !others.includes(word));
    const isWhole =
      more.length === 0 &&
      `/${path}`.endsWith(`/${own}`) &&
      others.length === 1 &&
      others.every((word) => last === plain(word));
    return isWhole ? WHOLE : BEGUN;
  };
  const isPath = query.includes("/") && typed.length > 0;
  const [first = ""] = typed;
  const inside = (parts: readonly string[]): Fit[] =>
    parts.flatMap((part, i) => {
      const fit = part.startsWith(first)
        ? fitOf({ rest: typed, isWhole: true }, parts.slice(i))
        : undefined;
      return fit === undefined ? [] : [fit === WHOLE ? BEGUN : fit];
    });
  return ({ place, path, task }) => {
    const folder = folderAt(place.slice(0, -path.length), task);
    if (isPath) {
      const parts = partsOf(path);
      const fits = folder.ways.flatMap((way) => fitOf(way, parts) ?? []).concat(inside(parts));
      if (fits.length > 0) return fits.reduce((best, fit) => (fit < best ? fit : best));
    }
    return words.length > 1 ? byWords(path.toLowerCase(), folder) : undefined;
  };
}

/** Narrows a list of projects to choose from by what is typed over it. */
export const PROJECT_FILTER = {
  label: "Filter projects",
  find: <T extends { readonly label: string }>(projects: readonly T[], typed: string) =>
    foundByName(projects, typed, ({ label }) => label),
  none: "No project matches.",
};
