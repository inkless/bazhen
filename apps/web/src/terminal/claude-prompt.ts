/** What is used here of the screen of xterm.js, which its headless one has too. */
export interface PromptScreen {
  readonly rows: number;
  readonly cols: number;
  readonly buffer: { readonly active: PromptBuffer };
}

interface PromptBuffer {
  /** The first row of the screen, below the history. */
  readonly baseY: number;
  getLine(y: number): PromptRow | undefined;
}

interface PromptRow {
  readonly length: number;
  getCell(x: number): { getChars(): string; isDim(): number } | undefined;
}

/** The row's text without what is drawn dim, which Claude Code suggests and nobody typed. */
function typedIn(row: PromptRow | undefined): string {
  let text = "";
  for (let x = 0; x < (row?.length ?? 0); x++) {
    const cell = row?.getCell(x);
    text += cell === undefined || cell.isDim() !== 0 ? " " : cell.getChars() || " ";
  }
  return text.trimEnd();
}

const charsIn = (row: PromptRow | undefined, x: number) => row?.getCell(x)?.getChars() ?? "";

/** Whether a row is one of the two lines that Claude Code draws its prompt between. */
const isEdge = (row: PromptRow | undefined, cols: number) =>
  charsIn(row, 0) === "─" && charsIn(row, Math.floor(cols / 2)) === "─";

/**
 * What is typed in Claude Code's prompt, read off its screen: its rows as one line, or null where no
 * prompt is drawn. A dialog takes the prompt's place, and marks a choice with the prompt's own "❯",
 * but not right under a line.
 */
export function readPrompt({ rows, cols, buffer: { active } }: PromptScreen): string | null {
  const at = (row: number) => active.getLine(active.baseY + row);
  let end: number | null = null;
  for (let row = rows - 1; row >= 0; row--) {
    if (!isEdge(at(row), cols)) continue;
    if (end === null || charsIn(at(row + 1), 0) !== "❯") {
      end = row;
      continue;
    }
    const typed = Array.from({ length: end - row - 1 }, (_, step) => typedIn(at(row + 1 + step)));
    return typed.join(" ").replace("❯", "").replaceAll(/\s+/g, " ").trim();
  }
  return null;
}
