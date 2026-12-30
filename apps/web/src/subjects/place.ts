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

const LETTERS = /[\p{L}\p{N}]/gu;

/** The fewest letters that are looked for across a name's words. */
const ACROSS = 3;

/** What is no letter, no digit and none of the marks that stand between a name's words. */
const MARK = /[^\p{L}\p{N}\s\-_./]/u;

/** `word` from the start of a word on, and where it has letters enough, going on in the next ones. */
function patternOf(word: string): RegExp {
  const letters = word.match(LETTERS) ?? [];
  const between = letters.length < ACROSS ? "" : String.raw`[^\p{L}\p{N}]*`;
  // "plans" is more than one plan, and not the start of `plan-scroll`.
  const plural = letters.at(-1) === "s" ? String.raw`(?!(?<=[^\p{L}\p{N}]s)[\p{L}\p{N}])` : "";
  return new RegExp(String.raw`(?<![\p{L}\p{N}])` + letters.join(between) + plural, "u");
}

/**
 * Whether a name has each word of what is `typed`, or all of them as one, from the start of a word on,
 * whatever stands between its own, as the daemon finds names: `foobar` is in `the foo-bar`. What is
 * typed with other marks, as in quotes, is in none so.
 */
export function wordedBy(typed: string): (name: string) => boolean {
  if (MARK.test(typed)) return () => false;
  const words = typed
    .toLowerCase()
    .split(/\s+/)
    .filter((word) => word.search(LETTERS) >= 0);
  const each = words.map(patternOf);
  const all = patternOf(words.join(""));
  return (name) => {
    const low = name.toLowerCase();
    return words.length > 0 && (all.test(low) || each.every((word) => word.test(low)));
  };
}

/** Those of `items` that `first` holds for, then those the next one does, and so on, each once. */
export const inTurn = <T>(
  items: readonly T[],
  ...first: readonly ((item: T) => boolean)[]
): T[] => [...new Set(first.flatMap((isIt) => items.filter(isIt)))];

/** How well a name fits what was typed, the best first: it is all of it; it begins so; or it has it further in. */
export type NameFit = 0 | 1 | 2;

/**
 * How well each name asked about fits what is `typed`, as `bare` has both: `lk214` is all of `LK-214`.
 * Several words may also each be the start of a part of it, in any order, as `lead lk` of `LK-lead`,
 * or run on from one into the next, as `foobar new` of `new-foo-bar`.
 * Undefined for one that doesn't fit, and for every one while nothing is typed.
 */
export function namedBy(typed: string): (name: string) => NameFit | undefined {
  const wanted = bare(typed);
  const literal = typed.trim().toLowerCase();
  const words = partsIn(typed);
  const isWorded = wordedBy(typed);
  return (name) => {
    if (wanted === "") return undefined;
    const whole = bare(name);
    if (whole === wanted) return 0;
    if (whole.startsWith(wanted)) return 1;
    if (whole.includes(wanted) || name.toLowerCase().includes(literal)) return 2;
    const parts = partsIn(name);
    const isOfStarts =
      words.length > 0 && words.every((word) => parts.some((part) => part.startsWith(word)));
    return isOfStarts || isWorded(name) ? 2 : undefined;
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

/** Narrows a list of projects to choose from by what is typed over it. */
export const PROJECT_FILTER = {
  label: "Filter projects",
  find: <T extends { readonly label: string }>(projects: readonly T[], typed: string) =>
    foundByName(projects, typed, ({ label }) => label),
  none: "No project matches.",
};
