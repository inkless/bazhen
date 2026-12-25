import { describe, expect, it } from "vitest";
import { selectionFailures } from "./selection-marks.ts";

const failing = (css: string, filled: string[] = []) =>
  selectionFailures({ "a.css": css }, filled, {}).length;

const EDGE = "box-shadow: var(--selection-edge);";
const FILL = "background: var(--selection-fill);";
const ROW = ".row[data-selected]";
const TINT = "background: var(--color-surface-selected);";

describe("selectionFailures", () => {
  it("passes a row with the shared edge, over any tint, and a control in FILLED with the fill", () => {
    expect(failing(`${ROW} { ${TINT} ${EDGE} }`)).toBe(0);
    expect(failing(`.switch[data-selected] { ${FILL} }`, [".switch[data-selected]"])).toBe(0);
  });

  it("fails a tint, a bar on one side or an edge of its own, and names the state", () => {
    const bar = "border-inline-start: 3px solid var(--color-accent);";
    const own = "box-shadow: inset 0 0 0 2px var(--color-accent);";
    expect(selectionFailures({ "a.css": `${ROW} { ${TINT} }` }, [], {})).toEqual([
      expect.stringMatching(/^a\.css: `\.row\[data-selected\]` is a selected state/),
    ]);
    expect(failing(`${ROW} { ${TINT} ${bar} }`)).toBe(1);
    expect(failing(`${ROW} { ${TINT} ${own} }`)).toBe(1);
  });

  it("fails a row that is filled, and a control in FILLED that is edged", () => {
    expect(failing(`${ROW} { ${FILL} }`)).toBe(1);
    expect(failing(`${ROW} { ${EDGE} }`, [ROW])).toBe(1);
  });

  it("fails a mark that only forced colours or the pointer draws, or that the pointer takes off", () => {
    expect(failing(`${ROW} { ${TINT} } ${ROW}[data-hovered] { ${EDGE} }`)).toBe(1);
    const forced = `@media (forced-colors: active) { ${ROW} { ${EDGE} } }`;
    expect(failing(`${ROW} { ${TINT} } ${forced}`)).toBe(1);
    expect(failing(`${ROW} { ${EDGE} } ${ROW}:hover { box-shadow: none; }`)).toBe(1);
  });

  it("asks nothing more of a rule that only narrows a marked state, but a state needs its mark", () => {
    const off = `${ROW}[data-disabled] { opacity: 0.45; }`;
    expect(failing(`${ROW} { ${EDGE} } ${off} ${ROW}:hover { ${TINT} }`)).toBe(0);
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
    expect(count(`.t[data-selected] { ${EDGE} }`)).toBe(1);
    expect(count(`${own} .t[data-selected][data-hovered] { ${TINT} }`)).toBe(1);
  });

  it("names a control in FILLED or TONED that no stylesheet draws", () => {
    expect(failing(`.a { ${TINT} }`, [".gone[data-selected]"])).toBe(1);
    const toned = { ".gone[data-selected]": "var(--ok)" };
    expect(selectionFailures({ "a.css": `.a { ${TINT} }` }, [], toned)).toHaveLength(1);
  });
});
