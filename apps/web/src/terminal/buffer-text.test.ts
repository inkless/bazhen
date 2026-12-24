import { Terminal } from "@xterm/headless";
import { describe, expect, it } from "vitest";
import { bufferText } from "./buffer-text.ts";

/** The text taken from a terminal 10 columns by 4 rows that was written `vt`. */
async function taken(vt: string, maxRows?: number) {
  const term = new Terminal({ cols: 10, rows: 4, scrollback: 100, allowProposedApi: true });
  await new Promise<void>((done) => term.write(vt, done));
  return bufferText(term.buffer.active, maxRows);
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
