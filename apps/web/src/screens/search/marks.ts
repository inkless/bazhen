import { wordsOf } from "../../subjects/search.ts";

export type Mark = { readonly text: string; readonly isFound: boolean };

const LITERAL = /[.*+?^${}()|[\]\\]/g;

/** `text` in parts, those that are a word of `find` told apart: each at a word's start, as the daemon finds it. */
export function marked(text: string, find: string): readonly Mark[] {
  const words = wordsOf(find)
    .toSorted((a, b) => b.length - a.length)
    .map((word) => {
      const literal = word.replace(LITERAL, String.raw`\$&`);
      return /^[a-z0-9]/i.test(word) ? `(?<![a-z0-9])${literal}` : literal;
    });
  if (words.length === 0) return [{ text, isFound: false }];
  return text
    .split(new RegExp(`(${words.join("|")})`, "giu"))
    .map((part, i) => ({ text: part, isFound: i % 2 === 1 }))
    .filter((part) => part.text !== "");
}
