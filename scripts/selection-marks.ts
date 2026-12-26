// What is selected, current or on is drawn one way (docs/standards/ui.md, Interactive widgets): a
// row, a tab, a link or a choice takes the shared ground, and a control in FILLED the shared fill.
// Both are declared once, in ui.css, and for a terminal in terminal.css; a control in TONED takes a
// fill of its own. The contrast test holds their colours. The focus ring is one line too, whose
// style ui.css turns on and off for every one (docs/standards/ui.md, Tokens).

import { cssDeclarations } from "../packages/web-ui/src/token-sheet.ts";

const GROUND = { property: "background", value: "var(--selection-ground)" };
/** What the ground may turn to under the pointer. */
const GROUND_HOVERED = "var(--color-surface-selected-hover)";
const FILL = { property: "background", value: "var(--selection-fill)" };

/** The controls filled when on, rather than grounded, as their stylesheets write them. */
export const FILLED: readonly string[] = [
  ".toggle-button[data-selected]",
  ".switch-track[data-selected]",
  ".checkbox-box[data-selected]",
  "[data-terminal] .key-bar .button[data-selected]",
];

/** The controls filled when on with a tone of their own, not the shared fill, and that fill. */
export const TONED: Readonly<Record<string, string>> = {
  "[data-terminal] .shells-button .toggle-button[data-selected]":
    "var(--color-terminal-banner-positive-bg)",
  '.bz-shell-top-needs[aria-current="page"]': "var(--color-tone-attention-solid-current)",
};

/** A selected state. The list of Go to marks its option with focus, which stays in its field. */
const STATE =
  /\[(?:data-selected|data-current|aria-(?:current|selected|checked|pressed))(?!="false")|:checked|\.command-palette-item\[data-focused/;
const NOT = /:not\((?:[^()]|\([^()]*\))*\)/g;
/** What narrows a state to when it is pointed at, focused, pressed or off. */
const NARROWED =
  /:(?:hover|active|disabled|focus(?:-visible|-within)?)\b|\[(?:data-(?:hovered|pressed|disabled|focus-visible)|aria-disabled)[^\]]*\]/g;
const HOVERED = /:hover\b|\[data-hovered\]/;
const OUTSIDE_PARENS = "(?![^(]*\\))";
const COMMA = new RegExp(`,\\s*${OUTSIDE_PARENS}`);
const LAST_COMPOUND = new RegExp(`^.*\\s${OUTSIDE_PARENS}`);

/** Each selected state in `sheets`, keyed by path, that isn't drawn by its shared mark. */
export function selectionFailures(
  sheets: Readonly<Record<string, string>>,
  filled: readonly string[] = FILLED,
  toned: Readonly<Record<string, string>> = TONED,
): string[] {
  const markOf = (state: string) => {
    const tone = toned[state];
    if (tone !== undefined) return { property: FILL.property, value: tone };
    return filled.includes(state) ? FILL : GROUND;
  };
  const states = new Map<string, { file: string; marked: boolean; other: Set<string> }>();
  for (const [file, css] of Object.entries(sheets)) {
    for (const { property, value, within } of cssDeclarations(css)) {
      if (within.some((block) => block.includes("forced-colors: active"))) continue;
      if (property.startsWith("--")) continue;
      for (const selector of (within.at(-1) ?? "").split(COMMA)) {
        const whole = selector.replace(NOT, "");
        const state = whole.replace(NARROWED, "");
        if (!STATE.test(state.replace(LAST_COMPOUND, ""))) continue;
        const drawn = states.get(state) ?? { file, marked: false, other: new Set<string>() };
        states.set(state, drawn);
        const mark = markOf(state);
        if (!property.startsWith(mark.property)) continue;
        if (mark === GROUND && value === GROUND_HOVERED && HOVERED.test(whole)) continue;
        if (value !== mark.value) drawn.other.add(`\`${selector}\` has \`${property}: ${value}\``);
        else if (whole === state) drawn.marked = true;
      }
    }
  }
  const failures = [...states].flatMap(([state, { file, marked, other }]) => {
    if (marked && other.size === 0) return [];
    const { property, value } = markOf(state);
    const found = other.size === 0 ? "" : ` Now ${[...other].join(", ")}.`;
    return `${file}: \`${state}\` is a selected state, so it needs \`${property}: ${value}\`, also under the pointer.${found} A button or a switch that is filled when on goes in FILLED in scripts/selection-marks.ts (docs/standards/ui.md, Interactive widgets).`;
  });
  return [
    ...failures,
    ...[...filled, ...Object.keys(toned)]
      .filter((state) => !states.has(state))
      .map(
        (state) =>
          `scripts/selection-marks.ts: no stylesheet has \`${state}\`, in FILLED or TONED.`,
      ),
  ];
}

const RING = "var(--focus-ring-width) var(--focus-ring-style) var(--color-focus-ring)";

/** Each outline in `sheets`, keyed by path, that is drawn by other than the shared ring. */
export function ringFailures(sheets: Readonly<Record<string, string>>): string[] {
  return Object.entries(sheets).flatMap(([file, css]) =>
    cssDeclarations(css)
      .filter(({ property, value }) => property === "outline" && value !== "none" && value !== RING)
      .filter(({ within }) => !within.some((block) => block.includes("forced-colors: active")))
      .map(
        ({ value, within }) =>
          `${file}: \`${within.at(-1) ?? ""}\` has \`outline: ${value}\`, where a ring is \`${RING}\`, so that it shows only after Tab or a list's arrows (docs/standards/ui.md, Tokens).`,
      ),
  );
}
