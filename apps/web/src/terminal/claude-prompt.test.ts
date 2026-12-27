import { Terminal } from "@xterm/headless";
import { describe, expect, it } from "vitest";
import { readPrompt } from "./claude-prompt.ts";

const COLS = 40;
const EDGE = "─".repeat(COLS);
const DIM = "\u001B[2m";
const PLAIN = "\u001B[22m";

/** What is read once `lines` are drawn, with `history` lines scrolled off the screen before them. */
async function read(lines: readonly string[], history = 0): Promise<string | null> {
  const term = new Terminal({ cols: COLS, rows: 14, allowProposedApi: true });
  const drawn = [...Array.from({ length: history }, () => "older"), ...lines].join("\r\n");
  await new Promise<void>((done) => {
    term.write(drawn, done);
  });
  return readPrompt(term);
}

describe("readPrompt", () => {
  it.each<[string, string[], string | null]>([
    ["nothing typed", [EDGE, "❯ ", EDGE, "  manual mode on"], ""],
    ["a no-break space after its mark", [EDGE, "❯\u00A0", EDGE], ""],
    ["a suggestion drawn dim", [EDGE, `❯ ${DIM}Try "fix the build"${PLAIN}`, EDGE], ""],
    ["a word", [EDGE, "❯ wait", EDGE], "wait"],
    ["a folded paste", [EDGE, "❯ [Pasted text #1 +8 lines]", EDGE], "[Pasted text #1 +8 lines]"],
    ["text on two rows", [EDGE, "❯ wait", "  and then", EDGE], "wait and then"],
    ["the mark typed in it", [EDGE, "❯ ❯", EDGE], "❯"],
    ["a command of the shell", [EDGE, "! ls", EDGE], null],
    ["no lower edge yet", [EDGE, "❯ "], null],
    ["nothing drawn", [], null],
  ])("reads a prompt with %s", async (_, lines, expected) => {
    expect(await read(lines)).toBe(expected);
  });

  it("reads the prompt, not a message sent before it", async () => {
    expect(await read(["❯ keep busy", "", "● ok", EDGE, "❯ ", EDGE])).toBe("");
  });

  it("reads the prompt on the screen, below the history", async () => {
    expect(await read([EDGE, "❯ wait", EDGE], 30)).toBe("wait");
  });

  it.each([
    [
      "a question",
      ["❯ ask me", EDGE, " ☐ Database", "Which?", "❯ 1. Postgres", "  2. SQLite", EDGE],
    ],
    ["its own answer marked", [EDGE, "Which?", "  1. Postgres", "❯ 2. Type something.", EDGE]],
    ["a command to approve", [EDGE, " Bash command", " Proceed?", " ❯ 1. Yes", "   2. No", EDGE]],
  ])("sees no prompt under %s", async (_, lines) => {
    expect(await read(lines)).toBeNull();
  });
});
