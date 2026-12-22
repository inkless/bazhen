// The web client's terminal against the widths `cargo xtask schema` measures in the holder's engine:
// the cells of every code point, and the cursor after streams a width a character can't say.

import headless from "@xterm/headless";
import { expect, it } from "vitest";
import { measureWidths } from "../apps/web/src/terminal/widths.ts";
import holderCells from "../packages/protocol/widths/cells.json" with { type: "json" };
import sequences from "../packages/protocol/widths/sequences.json" with { type: "json" };

/** The columns the holder's sequences were measured at. */
const COLS = 80;

const LAST = 0x10ffff;

/** Whether a terminal measures `code`: it acts on a control, and a surrogate is no character. */
const measured = (code: number) =>
  !(code < 0x20 || (code >= 0x7f && code < 0xa0) || (code >= 0xd800 && code < 0xe000));

const codes = Array.from({ length: LAST + 1 }, (_, code) => code).filter(measured);

/** The cells the holder gives each code point. */
const held = new Uint8Array(LAST + 1).fill(1);
for (const [lo = 0, hi = 0] of holderCells.zero) held.fill(0, lo, hi + 1);
for (const [lo = 0, hi = 0] of holderCells.two) held.fill(2, lo, hi + 1);

const ROWS = 1000;

/** Each code point the page's terminal and the holder give other widths, as [code, page, holder]. */
async function disagreements(): Promise<[string, number, number][]> {
  const term = new headless.Terminal({
    cols: COLS,
    rows: ROWS,
    scrollback: 0,
    allowProposedApi: true,
  });
  measureWidths(term);
  const found: [string, number, number][] = [];
  // A row each, between a letter and the "|" that shows where the code point's cells end.
  const read = codes.filter((code) => code !== 0x7c);
  for (let at = 0; at < read.length; at += ROWS) {
    const some = read.slice(at, at + ROWS);
    const rows = some.map((code) => `a${String.fromCodePoint(code)}|`);
    term.write(`\x1b[H\x1b[2J${rows.join("\r\n")}`, () => {
      for (const [y, code] of some.entries()) {
        const row = term.buffer.active.getLine(y);
        const page = [1, 2, 3].findIndex((x) => row?.getCell(x)?.getChars() === "|");
        const holder = held[code] ?? -1;
        if (page !== holder) found.push([code.toString(16), page, holder]);
      }
    });
  }
  await new Promise<void>((resolve) => term.write("", resolve));
  term.dispose();
  return found;
}

it("gives every code point the cells the holder gives it", async () => {
  expect((await disagreements()).slice(0, 10)).toEqual([]);
});

/** Where the page's cursor is after `text`, from 0. */
async function cursorAfter(text: string): Promise<{ column: number; row: number }> {
  const term = new headless.Terminal({ cols: COLS, rows: 24, allowProposedApi: true });
  measureWidths(term);
  await new Promise<void>((resolve) => term.write(text, resolve));
  const { cursorX: column, cursorY: row } = term.buffer.active;
  term.dispose();
  return { column, row };
}

/** The sequences a width can't bring into step, by the column xterm.js leaves its cursor at. */
const DRIFTS = new Map([
  // xterm.js gives a mark with nothing before it on the row a cell of its own.
  ["a combining mark at column 0", 1],
  // xterm.js repeats the letter with its mark, and the holder the mark alone.
  ["a repeat after a combining mark", 4],
  // With the letter forgotten at the cursor move, it repeats what is under the cursor.
  ["a repeat after a combining mark after a cursor move", 4],
]);

it.each(sequences.filter(({ name }) => !DRIFTS.has(name)))(
  "leaves the cursor where the holder does after $name",
  async ({ text, column, row }) => {
    expect(await cursorAfter(text)).toEqual({ column, row });
  },
);

// These hold what xterm.js does today, not what it should: one that fails means the drift is
// fixed or changed, and its entry in DRIFTS goes.
it.each(sequences.filter(({ name }) => DRIFTS.has(name)))(
  "known drift: leaves the cursor elsewhere than the holder after $name",
  async ({ name, text, column, row }) => {
    const page = await cursorAfter(text);
    expect(page).toEqual({ column: DRIFTS.get(name), row });
    expect(page.column).not.toBe(column);
  },
);
