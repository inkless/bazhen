import type { AskedQuestion } from "@bazhen/protocol/web";

/** The longest first line that is a title, in characters: the daemon refuses an agent a longer one. */
const TITLE_MAX = 120;

/** A part of what is asked below its title: a paragraph, line by line, or a simple list. */
export type AskedBlock =
  | { readonly kind: "text"; readonly text: string }
  | { readonly kind: "bullets"; readonly items: readonly string[] }
  | { readonly kind: "numbers"; readonly from: number; readonly items: readonly string[] };

export interface Asked {
  /**
   * Null where the first line is none: too long, as in what was asked before titles were, or a list's
   * own.
   */
  readonly title: string | null;
  readonly blocks: readonly AskedBlock[];
}

/** The item that `line` starts, and the number it has in a numbered list. */
function itemOf(line: string): { readonly number: number | null; readonly text: string } | null {
  const [, number, text] = /^\s*(?:[-*\u2022]|(\d{1,3})[.)])\s+(\S.*)$/.exec(line) ?? [];
  return text === undefined ? null : { number: number === undefined ? null : Number(number), text };
}

/** `blocks` with `line` after them; `isNew` where an empty line came before it. */
function withLine(blocks: readonly AskedBlock[], line: string, isNew: boolean): AskedBlock[] {
  const before = blocks.slice(0, -1);
  const last = blocks.at(-1);
  const item = itemOf(line);
  if (item === null) {
    if (isNew || last === undefined) return [...blocks, { kind: "text", text: line.trim() }];
    if (last.kind === "text") return [...before, { ...last, text: `${last.text}\n${line.trim()}` }];
    // A line set in under an item goes on with it.
    if (!/^\s/.test(line)) return [...blocks, { kind: "text", text: line.trim() }];
    const items = [...last.items.slice(0, -1), `${last.items.at(-1)}\n${line.trim()}`];
    return [...before, { ...last, items }];
  }
  const { number, text } = item;
  if (last !== undefined && last.kind === (number === null ? "bullets" : "numbers")) {
    return [...before, { ...last, items: [...last.items, text] }];
  }
  return [
    ...blocks,
    number === null
      ? { kind: "bullets", items: [text] }
      : { kind: "numbers", from: number, items: [text] },
  ];
}

/** What `summary`, a question in its agent's own words, is drawn as. */
export function askedOf(summary: string): Asked {
  const lines = summary.trim().split("\n");
  const first = firstLineOf(summary);
  const title = first.length > TITLE_MAX || itemOf(first) !== null ? null : first;
  let blocks: AskedBlock[] = [];
  let isNew = true;
  for (const line of title === null ? lines : lines.slice(1)) {
    if (line.trim() !== "") blocks = withLine(blocks, line, isNew);
    isNew = line.trim() === "";
  }
  return { title, blocks };
}

/** The first line of `summary`, which names it where all of it has no room. */
export const firstLineOf = (summary: string): string => summary.trim().split("\n", 1)[0] ?? "";

/** What is picked of `ask` once `label` is pressed, with `picks` picked before; again takes it back. */
export function pickedAfter(
  { options, many }: AskedQuestion,
  picks: readonly string[],
  label: string,
): readonly string[] {
  if (!many) return picks.includes(label) ? [] : [label];
  const isOn = (one: string) => (one === label ? !picks.includes(one) : picks.includes(one));
  return options.map((option) => option.label).filter(isOn);
}

/** The one text that answers a question: what was picked, a line each, then the person's words. */
export const answerOf = (picks: readonly string[], words: string): string =>
  picks.length === 0
    ? words
    : [picks.join("\n"), words.trim()].filter((part) => part !== "").join("\n\n");
