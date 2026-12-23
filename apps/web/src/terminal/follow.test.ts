import { Terminal } from "@xterm/headless";
import { describe, expect, it } from "vitest";
import { type Follow, watchFollow } from "./follow.ts";

const ROWS = 4;

/** Lets a write's parse be told, which is after its callback. */
const settle = () => new Promise<void>((done) => setTimeout(done));

/** A view of `lines` lines of output, and what it was told since they came. */
async function view(lines: number, scrollback = 100) {
  const term = new Terminal({ cols: 20, rows: ROWS, scrollback, allowProposedApi: true });
  const write = (vt: string) => new Promise<void>((done) => term.write(vt, done));
  const print = (count: number) => write("line\r\n".repeat(count));
  await print(lines);
  const told: Follow[] = [];
  const stop = watchFollow(term, (now) => told.push(now));
  return { term, write, print, told, stop };
}

describe("whether a view follows its terminal's output", () => {
  it("says nothing while output scrolls into view", async () => {
    const { print, told } = await view(20);
    await print(10);
    await settle();
    expect(told).toEqual([]);
  });

  it("stops at a scroll back, and follows again at the bottom", async () => {
    const { term, told } = await view(20);
    term.scrollLines(-5);
    term.scrollLines(5);
    expect(told).toEqual([
      { following: false, behind: 0, alternate: false },
      { following: true, behind: 0, alternate: false },
    ]);
  });

  it("counts the lines that came in since the view was scrolled back, wherever it goes", async () => {
    const { term, print, told } = await view(20);
    term.scrollLines(-5);
    await print(3);
    term.scrollLines(-2);
    await print(1);
    await settle();
    expect(told.at(-1)).toEqual({ following: false, behind: 4, alternate: false });
  });

  it("starts its count over each time the view is scrolled back", async () => {
    const { term, print, told } = await view(20);
    term.scrollLines(-5);
    await print(3);
    await settle();
    term.scrollToBottom();
    term.scrollLines(-1);
    expect(told.at(-1)).toEqual({ following: false, behind: 0, alternate: false });
  });

  it("goes on counting as old lines are trimmed from a full scrollback", async () => {
    const { term, print, told } = await view(40, 10);
    term.scrollLines(-2);
    await print(6);
    await settle();
    expect(told.at(-1)).toEqual({ following: false, behind: 6, alternate: false });
  });

  it("counts the whole scrollback once more than it holds has come in", async () => {
    const { term, print, told } = await view(40, 10);
    term.scrollLines(-2);
    await print(50);
    await settle();
    expect(told.at(-1)).toEqual({ following: false, behind: 10, alternate: false });
  });

  it("follows a program on the alternate screen, and keeps its place and count under it", async () => {
    const { term, write, print, told } = await view(20);
    term.scrollLines(-5);
    await print(3);
    await settle();
    await write("\u001b[?1049h");
    await settle();
    const during = told.at(-1);
    await write("\u001b[?1049l");
    await settle();
    expect([during, told.at(-1)]).toEqual([
      { following: true, behind: 0, alternate: true },
      { following: false, behind: 3, alternate: false },
    ]);
  });

  it("tells that a program took the alternate screen from a view at the bottom, and gave it back", async () => {
    const { write, told } = await view(20);
    await write("\u001b[?1049h");
    await settle();
    await write("\u001b[?1049l");
    await settle();
    expect(told.map(({ alternate }) => alternate)).toEqual([true, false]);
  });

  it("counts no line a resize moves in or out of the scrollback", async () => {
    const { term, print, told } = await view(20);
    term.scrollLines(-5);
    await print(1);
    await settle();
    term.resize(20, ROWS - 2);
    term.resize(20, ROWS + 2);
    await print(1);
    await settle();
    expect(told.slice(1)).toEqual([
      { following: false, behind: 1, alternate: false },
      { following: false, behind: 2, alternate: false },
    ]);
  });

  it("counts none a resize moves while a program is on the alternate screen", async () => {
    const { term, write, told } = await view(20);
    term.scrollLines(-5);
    await write("\u001b[?1049h");
    term.resize(20, ROWS - 2);
    await write("\u001b[?1049l");
    await settle();
    expect(told.at(-1)).toEqual({ following: false, behind: 0, alternate: false });
  });

  it("says nothing once stopped", async () => {
    const { term, told, stop } = await view(20);
    stop();
    term.scrollLines(-5);
    expect(told).toEqual([]);
  });
});
