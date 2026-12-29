import { wordsOf } from "../../subjects/search.ts";

export type Mark = { readonly text: string; readonly isFound: boolean };

const LITERAL = /[.*+?^${}()|[\]\\]/g;

/** What is no letter and no digit, which tells no name from another. */
const BETWEEN = String.raw`[^\p{L}\p{N}]`;

/** The fewest letters that are found in the middle of a word of a name. */
const WITHIN = 3;

/** A word in the quotes it was typed in. */
const QUOTED = /^["“”„](.*\S.*)["“”„]$/u;

/** `text` in parts, those that `pattern` has told apart. */
const split = (text: string, pattern: string): readonly Mark[] =>
  text
    .split(new RegExp(`(${pattern})`, "giu"))
    .map((part, i) => ({ text: part, isFound: i % 2 === 1 }))
    .filter((part) => part.text !== "");

const hasFound = (marks: readonly Mark[]) => marks.some(({ isFound }) => isFound);

const literally = (text: string) =>
  text
    .trim()
    .replace(LITERAL, String.raw`\$&`)
    .replace(/\s+/gu, String.raw`\s+`);

/** `word` at a word's start, as the daemon finds it; one in quotes to a word's end too. */
function patternOf(word: string): string {
  const quoted = QUOTED.exec(word)?.[1];
  const text = (quoted ?? word).trim();
  const start = /^[a-z0-9]/i.test(text) ? "(?<![a-z0-9])" : "";
  const end = quoted !== undefined && /[a-z0-9]$/i.test(text) ? "(?![a-z0-9])" : "";
  return start + literally(text) + end;
}

/**
 * `text` in parts, those that are a word of `find` told apart. Where the words stand together as they
 * were typed, only that is, and not each "the" beside it.
 */
export function marked(text: string, find: string): readonly Mark[] {
  const words = wordsOf(find);
  if (words.length === 0) return [{ text, isFound: false }];
  if (words.length > 1) {
    const together = split(text, words.map(patternOf).join(String.raw`\s+`));
    if (hasFound(together)) return together;
  }
  const longestFirst = words.toSorted((a, b) => b.length - a.length);
  return split(text, longestFirst.map(patternOf).join("|"));
}

/** The letters and digits of `typed`, whatever stands between them, at a word's start or `within` one. */
function inName(typed: string, within: boolean): string | null {
  const letters = typed.match(/[\p{L}\p{N}]/gu) ?? [];
  if (letters.length === 0 || (within && letters.length < WITHIN)) return null;
  return (within ? "" : String.raw`(?<![\p{L}\p{N}])`) + letters.join(`${BETWEEN}*`);
}

/** `name` with `typed` told apart where it has it, at a word's start if it is at one; else null. */
function inNameOf(name: string, typed: string): readonly Mark[] | null {
  for (const within of [false, true]) {
    const pattern = inName(typed, within);
    const marks = pattern === null ? [] : split(name, pattern);
    if (hasFound(marks)) return marks;
  }
  return null;
}

/** The words of `find` as a name has them: the folders of a path each by itself. */
const partsOf = (find: string) =>
  wordsOf(find)
    .flatMap((word) => word.split("/"))
    .filter((part) => /[\p{L}\p{N}]/u.test(part));

/** `name` in parts as `marked` has a text, but dashes are as good as spaces, and a word may be in another. */
export function markedName(name: string, find: string): readonly Mark[] {
  const together = inNameOf(name, find);
  if (together !== null) return together;
  const patterns = partsOf(find).flatMap((part) => {
    const isAtStart = hasFound(split(name, inName(part, false) ?? "(?!)"));
    return inName(part, !isAtStart) ?? [];
  });
  if (patterns.length === 0) return [{ text: name, isFound: false }];
  return split(name, patterns.toSorted((a, b) => b.length - a.length).join("|"));
}

/** Whether `name` lacks some of `find`, which its place then has. */
export const isPlaced = (name: string, find: string): boolean =>
  inNameOf(name, find) === null && partsOf(find).some((part) => inNameOf(name, part) === null);
