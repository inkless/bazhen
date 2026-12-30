import type { Seen, Shown } from "./charts.ts";

/** What a chart is called, by mermaid's name for its kind. */
const KINDS: Readonly<Record<string, string>> = {
  "flowchart-v2": "Flowchart",
  sequence: "Sequence diagram",
  classDiagram: "Class diagram",
  stateDiagram: "State diagram",
  er: "Entity diagram",
  gantt: "Gantt chart",
  pie: "Pie chart",
  mindmap: "Mind map",
  timeline: "Timeline",
  gitGraph: "Git graph",
};

/** What a chart is called, and what its picture says in words. */
export function wordsOf({ kind, words }: Pick<Shown, "kind" | "words">) {
  const called = KINDS[kind] ?? "Chart";
  return { called, says: words === "" ? called : `${called}: ${words}` };
}

/** The name of the page's `number`th chart in its history entry, which a reload finds again. */
export function nameOf(text: string, number: number): string {
  let sum = 0;
  for (const character of text) sum = (Math.imul(sum, 31) + (character.codePointAt(0) ?? 0)) | 0;
  return `${number} ${sum}`;
}

export type Unshown = Exclude<Seen, Shown>;

/** Why a chart is only its text. */
const WHY: Readonly<Record<Exclude<Unshown["is"], "mistake">, string>> = {
  "too-large": "The chart is too large to draw, so this is its text.",
  stopped: "The chart took too long to draw, so this is its text.",
  late: "The page's charts took too long to draw, so this is its text.",
  "too-many": "The page has more charts than are drawn, so this is its text.",
  failed: "The chart couldn't be drawn, so this is its text.",
  unavailable: "Charts can't be drawn now, so this is its text.",
};

/** Why there is no picture of a chart, in words. */
export const whyOf = (seen: Unshown): string => {
  if (seen.is !== "mistake") return WHY[seen.is];
  const at = seen.line === null ? "" : ` in line ${seen.line}`;
  return `The chart has a mistake${at}: ${seen.message}`;
};

/** A chart's `text` before its line `number`, counted from 1, that line with its end, and what is after it. */
export function aroundLine(text: string, number: number | null) {
  const lines = text.split(/(?<=\n)/);
  const at = number === null ? lines.length : number - 1;
  return {
    before: lines.slice(0, at).join(""),
    line: lines[at] ?? "",
    after: lines.slice(at + 1).join(""),
  };
}
