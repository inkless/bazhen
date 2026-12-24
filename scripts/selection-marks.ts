// What marks a selected, current or checked thing can be told at a glance (docs/standards/ui.md):
// each stylesheet rule for such a state draws something at 3:1 against what is around it. The
// contrast test holds pairs of tokens, and can't see which token a rule uses.

import { contrast, cssDeclarations, type Oklch } from "../packages/web-ui/src/token-sheet.ts";
import { terminalColours, themeColours } from "../packages/web-ui/src/token-values.ts";

const PAGE = "color-bg";
const RAIL = "color-surface-rail";
const DIALOG = "color-surface-raised";
const TERMINAL = "color-terminal-head";

/** Each rule for a selected state, as its stylesheet writes it, and the surfaces it is drawn on. */
export const SELECTED: Readonly<Record<string, readonly string[]>> = {
  ".agent-line[data-current]": [RAIL],
  '.bz-shell-rail-link[aria-current="page"]': [RAIL],
  ".command-palette-item[data-focused]": [DIALOG],
  ".gallery-index a[aria-current]": [PAGE],
  ".project-row[aria-current]": [DIALOG],
  ".segment[data-selected]": [RAIL],
  '.shell-line:has(.shell-line-open[aria-current="page"])': [RAIL],
  ".start-agent-projects li > button[aria-current]": [DIALOG],
  ".start-agent-role:has(:checked)": [DIALOG],
  ".tab[data-selected]": [PAGE],
  ".toggle-button[data-selected]": [PAGE],
  ':is(.bz-shell-top-link, .bz-shell-top-settings)[aria-current="page"]': [PAGE],
  "[data-terminal] .key-bar .button[data-selected]": [TERMINAL],
  "[data-terminal] .shells-button .toggle-button[data-selected]": [TERMINAL],
  "[data-terminal] .tab[data-selected]": [TERMINAL],
};

/** A selected state on the element a selector ends at, or on what that element holds. */
const STATE = /\[(?:data-selected|data-current|aria-(?:current|selected|checked|pressed))|:checked/;
const HOVER = /:hover|\[data-hovered\]/;
const OUTSIDE_PARENS = "(?![^(]*\\))";
const LAST_COMPOUND = new RegExp(`^.*\\s${OUTSIDE_PARENS}`);

const statesIn = (prelude: string, selected: Readonly<Record<string, readonly string[]>>) =>
  prelude
    .split(new RegExp(`,\\s*${OUTSIDE_PARENS}`))
    .filter(
      (s) =>
        Object.hasOwn(selected, s) || (STATE.test(s.replace(LAST_COMPOUND, "")) && !HOVER.test(s)),
    );

const EDGE = /^(?:border(?!-radius)|outline|box-shadow)/;
const coloursIn = (value: string) =>
  [...value.matchAll(/var\(--(color-[\w-]+)\)/g)].map((m) => m[1]!);

/** Every theme a page and a terminal on it can be in together. */
const LOOKS: readonly ReadonlyMap<string, Oklch>[] = (["light", "dark"] as const).flatMap((page) =>
  [false, true].flatMap((more) =>
    (["light", "dark"] as const).map(
      (set) => new Map<string, Oklch>([...themeColours(page, more), ...terminalColours(set)]),
    ),
  ),
);

/** The least contrast a mark has against any of `grounds`, in any look. */
const least = (mark: string, grounds: readonly string[]) =>
  Math.min(
    ...LOOKS.flatMap((look) =>
      grounds.map((ground) => {
        const [a, b] = [look.get(mark), look.get(ground)];
        return a === undefined || b === undefined ? 1 : contrast(a, b);
      }),
    ),
  );

/** Each selected state in `sheets`, keyed by path, that `selected` lacks or that is too faint. */
export function selectionFailures(
  sheets: Readonly<Record<string, string>>,
  selected: Readonly<Record<string, readonly string[]>>,
): string[] {
  const drawn = new Map<string, { file: string; fills: string[]; edges: string[] }>();
  for (const [file, css] of Object.entries(sheets)) {
    for (const { property, value, within } of cssDeclarations(css)) {
      if (within.some((block) => block.includes("forced-colors"))) continue;
      for (const selector of statesIn(within.at(-1) ?? "", selected)) {
        const rule = drawn.get(selector) ?? { file, fills: [], edges: [] };
        drawn.set(selector, rule);
        if (property.startsWith("background")) rule.fills.push(...coloursIn(value));
        else if (EDGE.test(property)) rule.edges.push(...coloursIn(value));
      }
    }
  }
  const failures = [...drawn].flatMap(([selector, { file, fills, edges }]) => {
    const grounds = selected[selector];
    if (grounds === undefined) {
      return `${file}: \`${selector}\` isn't in SELECTED in scripts/selection-marks.ts. Add it with the surfaces it is drawn on.`;
    }
    const best = Math.max(
      1,
      ...fills.map((fill) => least(fill, grounds)),
      ...edges.map((edge) => least(edge, [...grounds, ...fills])),
    );
    return best >= 3
      ? []
      : `${file}: what \`${selector}\` draws is ${best.toFixed(2)}:1 at best in some theme against ${grounds.join(", ")}, and needs 3:1. Give it the accent edge or the accent fill, in a terminal from its own colours (docs/standards/ui.md, Interactive widgets).`;
  });
  const missing = Object.keys(selected).filter((selector) => !drawn.has(selector));
  return [
    ...failures,
    ...missing.map(
      (selector) =>
        `scripts/selection-marks.ts: no stylesheet has \`${selector}\`. Draw that state, or take it out of SELECTED.`,
    ),
  ];
}
