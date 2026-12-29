import { Terminal } from "@xterm/headless";
import { describe, expect, it } from "vitest";
import { type Cell, bufferText } from "./buffer-text.ts";

/** The text taken from a terminal 10 columns by 4 rows that was written `vt`. */
async function taken(vt: string, maxRows?: number, at?: Cell) {
  const term = new Terminal({ cols: 10, rows: 4, scrollback: 100, allowProposedApi: true });
  await new Promise<void>((done) => term.write(vt, done));
  return bufferText(term.buffer.active, {
    ...(maxRows !== undefined && { maxRows }),
    ...(at && { at }),
  });
}

describe("a terminal's text", () => {
  it("has its history and its screen, a line each", async () => {
    expect(await taken("1\r\n2\r\n3\r\n4\r\n5\r\n6")).toEqual({
      text: "1\n2\n3\n4\n5\n6",
      fullScreen: false,
      isCut: false,
    });
  });

  it("joins the rows the terminal wrapped, and no others", async () => {
    const { text } = await taken("https://example.com/a/long\r\n1234567890\r\nnext");
    expect(text).toBe("https://example.com/a/long\n1234567890\nnext");
  });

  it("keeps a space where a line wrapped", async () => {
    expect((await taken("echo four five")).text).toBe("echo four five");
    expect((await taken("123456789 next")).text).toBe("123456789 next");
  });

  it("puts no space where a wide character didn't fit at the end of a row", async () => {
    expect((await taken("123456789界面")).text).toBe("123456789界面");
  });

  it("keeps blank lines between text, and drops trailing spaces and the blank rows at the end", async () => {
    expect((await taken("one   \r\n\r\n  two\r\n\r\n")).text).toBe("one\n\n  two");
  });

  it("is empty when nothing has been written", async () => {
    expect((await taken("")).text).toBe("");
  });

  it("is only the screen while a program has the alternate one", async () => {
    expect(await taken("1\r\n2\r\n3\r\n4\r\n5\u001b[?1049h\u001b[Hpager")).toEqual({
      text: "pager",
      fullScreen: true,
      isCut: false,
    });
  });

  it("is the last rows of a history longer than the most it takes, and says so", async () => {
    expect(await taken("1\r\n2\r\n3\r\n4\r\n5\r\n6", 5)).toEqual({
      text: "2\n3\n4\n5\n6",
      fullScreen: false,
      isCut: true,
    });
  });

  it("leaves out the rest of a line whose start is past the most it takes", async () => {
    expect(await taken("abcdefghijklmnopqrstuvwxy\r\n2\r\n3\r\n4", 4)).toMatchObject({
      text: "2\n3\n4",
      isCut: true,
    });
  });

  it("is the last rows of a line that is longer than the most it takes", async () => {
    expect(await taken("abcdefghijklmnopqrstuvwxyz0123456789ABCDEFGHIJ", 2)).toMatchObject({
      text: "456789ABCDEFGHIJ",
      isCut: true,
    });
  });
});

/** The word a press on column `x` of row `y` finds in what was written, and where it starts. */
async function pressed(vt: string, x: number, y: number) {
  const { text, pressed: word } = await taken(vt, undefined, { x, y });
  return [text.slice(word?.start, word?.end), word?.start];
}

describe("the word that was pressed", () => {
  it("is the one at the cell, on a line of the history or of the screen", async () => {
    const lines = "one two\r\n2\r\n3\r\n4\r\n5\r\nsix ten";
    expect(await pressed(lines, 5, 0)).toEqual(["two", 4]);
    expect(await pressed(lines, 0, 5)).toEqual(["six", 16]);
  });

  it("is whole where the terminal wrapped it, from either row", async () => {
    const line = "see a/long/path/x now";
    for (const [x, y] of [
      [6, 0],
      [2, 1],
    ] as const) {
      expect(await pressed(line, x, y)).toEqual(["a/long/path/x", 4]);
    }
  });

  it("ends at a quote or a bracket", async () => {
    expect(await pressed("f('a.ts')", 5, 0)).toEqual(["a.ts", 3]);
  });

  it("is counted by characters, not cells, after wide ones", async () => {
    expect(await pressed("界面 ok", 5, 0)).toEqual(["ok", 3]);
    expect(await pressed("界面 ok", 3, 0)).toEqual(["界面", 0]);
  });

  it("is the nearest on the line for a press beside it", async () => {
    expect(await pressed("  ab   cd", 0, 0)).toEqual(["ab", 2]);
    expect(await pressed("ab    cd", 4, 0)).toEqual(["cd", 6]);
    expect(await pressed("ab cd\r\nnext", 9, 0)).toEqual(["cd", 3]);
  });

  it("has no character on a blank line, or under the last one", async () => {
    expect(await pressed("one\r\n\r\ntwo", 3, 1)).toEqual(["", 4]);
    expect(await pressed("one\r\ntwo", 3, 3)).toEqual(["", 7]);
  });

  it("isn't said where nothing was pressed", async () => {
    expect(await taken("one")).not.toHaveProperty("pressed");
  });
});
