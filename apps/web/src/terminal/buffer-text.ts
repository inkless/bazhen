import { MAX_ROWS } from "@bazhen/protocol/web";
import { scrollbackFor } from "./snapshot.ts";

/** A terminal's text, as it was when it was taken. */
export interface BufferText {
  readonly text: string;
  /** It is a full-screen program's screen, whose history only the program has. */
  readonly fullScreen: boolean;
  /** Older rows were left out. */
  readonly isCut: boolean;
  /** Where a finger pressed: the word there, or the nearest on its line, or no character of a blank one. */
  readonly pressed?: Stretch;
}

/** Characters of a text, up to `end` and without it. */
export interface Stretch {
  readonly start: number;
  readonly end: number;
}

/** A cell by its column and its row in the buffer, both from 0. */
export interface Cell {
  readonly x: number;
  readonly y: number;
}

/** What is used here of a buffer of xterm.js, which its headless one has too. */
interface TextBuffer {
  readonly type: "normal" | "alternate";
  readonly length: number;
  getLine(y: number): Row | undefined;
}

interface Row {
  /** It goes on from the row before. */
  readonly isWrapped: boolean;
  translateToString(trimRight?: boolean, startColumn?: number, endColumn?: number): string;
}

/** The most a terminal that keeps the default history can have, so one's text is never cut. */
const TEXT_ROWS = scrollbackFor(null) + MAX_ROWS;

/**
 * The text in `buffer`, a line for each line written: rows the terminal wrapped are one again. A
 * row a program ended itself ends its line. It is at most the last `maxRows` rows, from the first
 * line that starts in them. With `at`, it says which word is there.
 */
export function bufferText(
  buffer: TextBuffer,
  { maxRows = TEXT_ROWS, at }: { maxRows?: number; at?: Cell } = {},
): BufferText {
  const first = Math.max(0, buffer.length - maxRows);
  const from = first > 0 ? lineStart(buffer, first) : 0;
  const lines: string[] = [];
  let line = "";
  /** Where the line starts in the text. */
  let start = 0;
  /** How far into its line `at` is, once its row has come. */
  let column: number | null = null;
  let pressed: Stretch | undefined;
  for (let y = from; y < buffer.length; y++) {
    if (y === at?.y) {
      column = line.length + (buffer.getLine(y)?.translateToString(false, 0, at.x).length ?? 0);
    }
    // It trims empty cells alone, such as the one a wide character didn't fit in before it wrapped.
    line += buffer.getLine(y)?.translateToString(true) ?? "";
    if (buffer.getLine(y + 1)?.isWrapped === true) continue;
    line = line.trimEnd();
    lines.push(line);
    if (column !== null) {
      const word = wordAt(line, column);
      pressed = { start: start + word.start, end: start + word.end };
      column = null;
    }
    start += line.length + 1;
    line = "";
  }
  while (lines.at(-1) === "") lines.pop();
  const text = lines.join("\n");
  return {
    text,
    fullScreen: buffer.type === "alternate",
    isCut: first > 0,
    // A blank row under the last line is no longer in the text.
    ...(pressed && {
      pressed: {
        start: Math.min(pressed.start, text.length),
        end: Math.min(pressed.end, text.length),
      },
    }),
  };
}

/** What a double click takes for a word in xterm.js, so a path or an address is one. */
const WORD = /[^\s()[\]{}'",`]+/g;

/** The word of `line` at `column`, or the nearest to it: no character where the line has none. */
function wordAt(line: string, column: number): Stretch {
  let nearest: Stretch = { start: 0, end: 0 };
  let least = Number.POSITIVE_INFINITY;
  for (const { index, 0: word } of line.matchAll(WORD)) {
    const end = index + word.length;
    const away = Math.max(index - column, column - (end - 1), 0);
    if (away >= least) break;
    least = away;
    nearest = { start: index, end };
  }
  return nearest;
}

/** The first row from `first` on that starts a line, or `first` where one line fills them all. */
function lineStart(buffer: TextBuffer, first: number): number {
  for (let y = first; y < buffer.length; y++) {
    if (buffer.getLine(y)?.isWrapped === false) return y;
  }
  return first;
}
