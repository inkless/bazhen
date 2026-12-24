// What is selected, current or on is drawn one way (docs/standards/ui.md, Interactive widgets): a
// row, a tab or a link takes the shared edge, and a control in FILLED the shared fill. Both are
// declared once, in ui.css, and for a terminal in terminal.css; the contrast test holds their colours.

import { cssDeclarations } from "../packages/web-ui/src/token-sheet.ts";

const EDGE = { property: "box-shadow", value: "var(--selection-edge)" };
const FILL = { property: "background", value: "var(--selection-fill)" };

/** The controls filled when on, rather than edged, as their stylesheets write them. */
export const FILLED: readonly string[] = [
  ".segment[data-selected]",
  ".toggle-button[data-selected]",
  ':is(.bz-shell-top-link, .bz-shell-top-settings)[aria-current="page"]',
  "[data-terminal] .key-bar .button[data-selected]",
  "[data-terminal] .shells-button .toggle-button[data-selected]",
];

/** A selected state. The list of Go to marks its option with focus, which stays in its field. */
const STATE =
  /\[(?:data-selected|data-current|aria-(?:current|selected|checked|pressed))(?!="false")|:checked|\.command-palette-item\[data-focused/;
const NOT = /:not\((?:[^()]|\([^()]*\))*\)/g;
/** What narrows a state to when it is pointed at, focused, pressed or off. */
const NARROWED =
  /:(?:hover|active|disabled|focus(?:-visible|-within)?)\b|\[(?:data-(?:hovered|pressed|disabled|focus-visible)|aria-disabled)[^\]]*\]/g;
const OUTSIDE_PARENS = "(?![^(]*\\))";
const COMMA = new RegExp(`,\\s*${OUTSIDE_PARENS}`);
const LAST_COMPOUND = new RegExp(`^.*\\s${OUTSIDE_PARENS}`);

/** Each selected state in `sheets`, keyed by path, that isn't drawn by its shared mark. */
export function selectionFailures(
  sheets: Readonly<Record<string, string>>,
  filled: readonly string[] = FILLED,
): string[] {
  const states = new Map<string, { file: string; marked: boolean; other: Set<string> }>();
  for (const [file, css] of Object.entries(sheets)) {
    for (const { property, value, within } of cssDeclarations(css)) {
      if (within.some((block) => block.includes("forced-colors"))) continue;
      for (const selector of (within.at(-1) ?? "").split(COMMA)) {
        const whole = selector.replace(NOT, "");
        const state = whole.replace(NARROWED, "");
        if (!STATE.test(state.replace(LAST_COMPOUND, ""))) continue;
        const drawn = states.get(state) ?? { file, marked: false, other: new Set<string>() };
        states.set(state, drawn);
        const mark = filled.includes(state) ? FILL : EDGE;
        if (!property.startsWith(mark.property)) continue;
        if (value !== mark.value) drawn.other.add(`\`${selector}\` has \`${property}: ${value}\``);
        else if (whole === state) drawn.marked = true;
      }
    }
  }
  const failures = [...states].flatMap(([state, { file, marked, other }]) => {
    if (marked && other.size === 0) return [];
    const { property, value } = filled.includes(state) ? FILL : EDGE;
    const found = other.size === 0 ? "" : ` Now ${[...other].join(", ")}.`;
    return `${file}: \`${state}\` is a selected state, so it needs \`${property}: ${value}\`, also under the pointer.${found} A button or a switch that is filled when on goes in FILLED in scripts/selection-marks.ts (docs/standards/ui.md, Interactive widgets).`;
  });
  return [
    ...failures,
    ...filled
      .filter((state) => !states.has(state))
      .map((state) => `scripts/selection-marks.ts: no stylesheet has \`${state}\`, in FILLED.`),
  ];
}
