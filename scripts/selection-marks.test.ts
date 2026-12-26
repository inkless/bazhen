import { describe, expect, it } from "vitest";
import { FILLED, ringFailures, selectionFailures } from "./selection-marks.ts";

const failing = (css: string, filled: string[] = []) =>
  selectionFailures({ "a.css": css }, filled, {}).length;

const GROUND = "background: var(--selection-ground);";
const FILL = "background: var(--selection-fill);";
const ROW = ".row[data-selected]";
const TINT = "background: var(--color-surface-hover);";
const OVER = "background: var(--color-surface-selected-hover);";

describe("selectionFailures", () => {
  it("passes a row with the shared ground and a control in FILLED with the fill", () => {
    expect(failing(`${ROW} { ${GROUND} }`)).toBe(0);
    expect(failing(`.switch[data-selected] { ${FILL} }`, [".switch[data-selected]"])).toBe(0);
  });

  it("fails a ground of its own, a bar on one side or an edge, and names the state", () => {
    const bar = "border-inline-start: 3px solid var(--color-accent);";
    const own = "box-shadow: inset 0 0 0 2px var(--color-accent);";
    expect(selectionFailures({ "a.css": `${ROW} { ${TINT} }` }, [], {})).toEqual([
      expect.stringMatching(/^a\.css: `\.row\[data-selected\]` is a selected state/),
    ]);
    expect(failing(`${ROW} { ${bar} }`)).toBe(1);
    expect(failing(`${ROW} { ${own} }`)).toBe(1);
    expect(failing(`${ROW} { box-shadow: var(--selection-edge); }`)).toBe(1);
  });

  it("fails a row or a segment that is filled, and a control in FILLED that is grounded", () => {
    expect(failing(`${ROW} { ${FILL} }`)).toBe(1);
    const segment = ".segment[data-selected]";
    const listed = FILLED.filter((state) => state === segment);
    expect(failing(`${segment} { ${FILL} }`, listed)).toBe(1);
    expect(failing(`${ROW} { ${GROUND} }`, [ROW])).toBe(1);
  });

  it("fails a mark that only forced colours or the pointer draws, or that the pointer takes off", () => {
    expect(failing(`${ROW} { ${TINT} } ${ROW}[data-hovered] { ${GROUND} }`)).toBe(1);
    const forced = `@media (forced-colors: active) { ${ROW} { ${GROUND} } }`;
    expect(failing(`${ROW} { color: red; } ${forced}`)).toBe(1);
    expect(failing(`${ROW} { ${GROUND} } ${ROW}:hover { ${TINT} }`)).toBe(1);
  });

  it("lets the pointer, and nothing else, turn the ground to its hovered grey", () => {
    expect(failing(`${ROW} { ${GROUND} } ${ROW}:hover { ${OVER} }`)).toBe(0);
    expect(failing(`${ROW} { ${OVER} }`)).toBe(1);
  });

  it("asks nothing of a rule that only sets what a selected thing's insides are drawn in", () => {
    expect(failing(`:where([data-selected], [aria-current]) { --color-text: red; }`)).toBe(0);
  });

  it("asks nothing more of a rule that only narrows a marked state, but a state needs its mark", () => {
    const off = `${ROW}[data-disabled] { opacity: 0.45; }`;
    expect(failing(`${ROW} { ${GROUND} } ${off}`)).toBe(0);
    expect(failing(off)).toBe(1);
    expect(failing(`${ROW} { color: var(--color-text); }`)).toBe(1);
  });

  it("asks nothing of what isn't selected, or of what sits inside a selected thing", () => {
    expect(failing(`.row:not([data-selected]) { ${TINT} }`)).toBe(0);
    expect(failing(`.row:not(:has([aria-current="page"])) { ${TINT} }`)).toBe(0);
    expect(failing(`.row[aria-selected="false"] { ${TINT} }`)).toBe(0);
    expect(failing(`.row[aria-current="page"] .chip { ${TINT} }`)).toBe(0);
  });

  it("asks for each state of a list, one a row holds, and Go to's focused option", () => {
    expect(failing(`.a[aria-current="page"], .b:has(:checked) { ${TINT} }`)).toBe(2);
    expect(failing(`.command-palette-item[data-focused] { ${TINT} }`)).toBe(1);
  });

  it("holds a control in TONED to its own fill, also under the pointer", () => {
    const toned = { ".t[data-selected]": "var(--ok)" };
    const count = (css: string) => selectionFailures({ "a.css": css }, [], toned).length;
    const own = ".t[data-selected] { background: var(--ok); }";
    expect(count(own)).toBe(0);
    expect(count(`.t[data-selected] { ${FILL} }`)).toBe(1);
    expect(count(`.t[data-selected] { ${GROUND} }`)).toBe(1);
    expect(count(`${own} .t[data-selected][data-hovered] { ${TINT} }`)).toBe(1);
  });

  it("names a control in FILLED or TONED that no stylesheet draws", () => {
    expect(failing(`.a { ${TINT} }`, [".gone[data-selected]"])).toBe(1);
    const toned = { ".gone[data-selected]": "var(--ok)" };
    expect(selectionFailures({ "a.css": `.a { ${TINT} }` }, [], toned)).toHaveLength(1);
  });
});

const rings = (css: string) => ringFailures({ "a.css": css }).length;

describe("ringFailures", () => {
  const RING = "var(--focus-ring-width) var(--focus-ring-style) var(--color-focus-ring)";

  it("passes the shared ring, one taken off, and what forced colours draw", () => {
    expect(rings(`.a:focus-visible { outline: ${RING}; } .b { outline: none; }`)).toBe(0);
    expect(rings("@media (forced-colors: active) { .a { outline: 2px solid Highlight; } }")).toBe(
      0,
    );
  });

  it("fails a ring that is always drawn, and names it", () => {
    const always = "var(--focus-ring-width) solid var(--color-focus-ring)";
    expect(ringFailures({ "a.css": `.a:focus-visible { outline: ${always}; }` })).toEqual([
      expect.stringMatching(
        /^a\.css: `\.a:focus-visible` has `outline: var\(--focus-ring-width\) solid/,
      ),
    ]);
    expect(rings(`@media (forced-colors: none) { .a { outline: 1px solid red; } }`)).toBe(1);
  });
});
