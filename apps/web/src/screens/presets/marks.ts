import type { FilledIn, TextPiece } from "@bazhen/protocol/web";

/** What each part Bazhen fills in is called. */
export const CALLED: Readonly<Record<FilledIn, string>> = {
  folder: "the project's folder",
  name: "the agent's name",
  worktree: "the worktree's folder",
  repository: "the repository's folder",
  branch: "the branch",
  start: "where the branch starts",
};

/** Private characters around a name, which no text a person writes has. */
const MARK = /\uE000([a-z]+)\uE001/;

/** `pieces` as one text, each part filled in standing in it as a mark that `split` finds again. */
export const joined = (pieces: readonly TextPiece[]): string =>
  pieces
    .map((piece) => (piece.kind === "words" ? piece.text : `\uE000${piece.with}\uE001`))
    .join("");

const isFilledIn = (name: string): name is FilledIn => Object.hasOwn(CALLED, name);

/** `text` as its words and, between them, what each part filled in is called. */
export function split(
  text: string,
): readonly { readonly text: string; readonly isMark: boolean }[] {
  return text
    .split(MARK)
    .map((part, i) =>
      i % 2 === 1 && isFilledIn(part)
        ? { text: CALLED[part], isMark: true }
        : { text: part, isMark: false },
    )
    .filter((part) => part.text !== "");
}

/** What is filled in somewhere in `pieces`, each once, in words: "a and b". */
export function filledIn(pieces: readonly TextPiece[]): string | null {
  const names = new Set(
    pieces.flatMap((piece) => (piece.kind === "filled" ? [CALLED[piece.with]] : [])),
  );
  return names.size === 0 ? null : [...names].join(" and ");
}
