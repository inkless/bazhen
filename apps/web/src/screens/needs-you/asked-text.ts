import type { AskedQuestion, QuestionAnswer } from "@bazhen/protocol/web";
import type { Answered } from "../../subjects/needs-you.ts";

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

/** Whether `answered` is an answer: something picked, or words of the person's own. */
export const isAnswer = ({ picks, text }: Answered): boolean => answerOf(picks, text).trim() !== "";

/**
 * The one text that `answers` the questions `asks`, in their order: the answer alone where there is
 * one question, else each under its question, less those with none yet.
 */
export function replyOf(asks: readonly AskedQuestion[], answers: readonly Answered[]): string {
  const texts = answers.map(({ picks, text }) => answerOf(picks, text));
  if (asks.length < 2) return texts[0] ?? "";
  return asks
    .map(({ question }, at) => ({ question, text: texts[at]?.trim() ?? "" }))
    .filter(({ text }) => text !== "")
    .map(({ question, text }) => `${question ?? ""}\n${text}`)
    .join("\n\n");
}

/** How many of several questions Send still waits for, in words; nothing once each has an answer. */
export function leftOpen(answers: readonly Answered[]): string {
  const open = answers.filter((one) => !isAnswer(one)).length;
  if (open === 0) return "";
  return `${open} of ${answers.length} ${open === 1 ? "has" : "have"} no answer yet`;
}

/** `answers` as a harness takes them apart: what was picked, and the words where there are any. */
export const partsOf = (answers: readonly Answered[]): QuestionAnswer[] =>
  answers.map(({ picks, text }) => ({
    picks: [...picks],
    ...(text.trim() !== "" && { words: text }),
  }));

/**
 * The question a key that picks is for: the one focus is in, `focused`, else the first with no
 * answer yet, else the last.
 */
export function questionFor(answers: readonly Answered[], focused: number | null): number {
  if (focused !== null) return focused;
  const open = answers.findIndex((one) => !isAnswer(one));
  return open === -1 ? answers.length - 1 : open;
}

/** The next question with no answer yet after `at`, or before it where none is; null for none. */
export function nextOpen(answers: readonly Answered[], at: number): number | null {
  const isOpen = (one: number) => {
    const answered = answers[one];
    return answered !== undefined && !isAnswer(answered);
  };
  const places = answers.map((_, step) => (at + 1 + step) % answers.length);
  return places.find(isOpen) ?? null;
}
