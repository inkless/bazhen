import { describe, expect, it } from "vitest";
import { selectionFailures } from "./selection-marks.ts";

const RAIL = ["color-surface-rail"];
const failing = (css: string, selected: Record<string, string[]>) =>
  selectionFailures({ "a.css": css }, selected).length;
const drawn = (body: string, grounds = RAIL) =>
  failing(`.row[data-selected] { ${body} }`, { ".row[data-selected]": grounds });

const edge = (token: string) => `box-shadow: inset 0 0 0 1.5px var(--${token});`;

describe("selectionFailures", () => {
  it("fails a state marked only by a surface shade, and names it", () => {
    const css = ".row[data-selected] { background: var(--color-surface-selected); }";
    expect(selectionFailures({ "a.css": css }, { ".row[data-selected]": RAIL })).toEqual([
      expect.stringMatching(/^a\.css: what `\.row\[data-selected\]` draws is 1\.\d+:1/),
    ]);
  });

  it("passes the accent as an edge round a surface shade, or as the fill", () => {
    expect(drawn(`background: var(--color-surface-selected); ${edge("color-accent")}`)).toBe(0);
    expect(drawn("background: var(--color-accent);")).toBe(0);
  });

  it("fails an edge that is lost in the state's own fill", () => {
    expect(drawn(edge("color-accent"), ["color-bg"])).toBe(0);
    const fill = "background: var(--color-border);";
    expect(drawn(`${edge("color-accent")} ${fill}`, ["color-bg"])).toBe(1);
  });

  it("fails the page's accent in a terminal, which may be in the other theme", () => {
    expect(drawn(edge("color-accent"), ["color-terminal-head"])).toBe(1);
    expect(drawn(edge("color-terminal-tone-accent"), ["color-terminal-head"])).toBe(0);
    // 3.08:1 on a dark terminal and 2.51:1 on a light one.
    expect(drawn(edge("color-tone-attention-solid"), ["color-terminal-head"])).toBe(1);
  });

  it("counts no mark that only forced colours or the pointer draws", () => {
    const accent = "{ background: var(--color-accent); }";
    const faint = ".row[data-selected] { background: var(--color-surface-selected); }";
    const table = { ".row[data-selected]": RAIL };
    expect(failing(`${faint} .row[data-selected][data-hovered] ${accent}`, table)).toBe(1);
    expect(
      failing(`${faint} @media (forced-colors: active) { .row[data-selected] ${accent} }`, table),
    ).toBe(1);
  });

  it("asks for a state the table lacks, each of a list's, but not for what sits inside one", () => {
    const fill = "{ background: var(--color-accent); }";
    expect(failing(`.a[aria-current="page"], .b:has(:checked) ${fill}`, {})).toBe(2);
    expect(failing(`.a[aria-current="page"] .chip ${fill}`, {})).toBe(0);
  });

  it("judges a state only the table says is one, as a list's focused option", () => {
    const table = { ".option[data-focused]": RAIL };
    const css = ".option[data-focused] { background: var(--color-surface-selected); }";
    expect(failing(css, table)).toBe(1);
    expect(failing(css, {})).toBe(0);
  });

  it("names a state in the table that no stylesheet draws", () => {
    expect(failing(".a { color: var(--color-text); }", { ".gone[data-selected]": RAIL })).toBe(1);
  });
});
