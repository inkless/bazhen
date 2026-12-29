import { render } from "mermaid";
import { expect, it } from "vitest";
import { looksOf, lookOf } from "./colours.ts";

const named = new Map([
  ["surface-raised", "#202122"],
  ["text", "#f0f1f2"],
  ["border-strong", "#808182"],
]);
const look = lookOf((name) => named.get(name) ?? "#445566", true);

it("draws a chart in the page's own colours, as mermaid names them", async () => {
  const { svg } = await render("c", "flowchart LR\n A[One] --> B[Two]", {
    config: { theme: "base", output: { cssVariables: false }, themeVariables: look },
  } as Parameters<typeof render>[2]);
  for (const colour of named.values()) expect(svg).toContain(colour);
  expect(look["darkMode"]).toBe(true);
});

it("has a colour of its own for each part of a chart that is told apart by it", () => {
  let count = 0;
  const each = lookOf(() => {
    count += 1;
    return `#0000${String(count).padStart(2, "0")}`;
  }, false);
  const series = String(each["seriesColorArray"]).split(",");
  expect([series.length, new Set(series).size]).toEqual([8, 8]);
});

const SLICES = lookOf((name) => (name === "bg" ? "#101112" : "#445566"), true);

it("parts the slices of a pie by the page's own ground, not in black", async () => {
  const { svg } = await render("c", 'pie\n "a" : 1\n "b" : 2', {
    config: { theme: "base", output: { cssVariables: false }, themeVariables: SLICES },
  } as Parameters<typeof render>[2]);
  expect([svg.includes('stroke="#101112"'), /stroke="(?:black|#000(?:000)?)"/.test(svg)]).toEqual([
    true,
    false,
  ]);
});

it("has each scheme's own colours, of the theme and contrast the page is in", async () => {
  const page = await looksOf("bazhen", false);
  expect([page.light["darkMode"], page.dark["darkMode"]]).toEqual([false, true]);
  const others = [await looksOf("gruvbox", false), await looksOf("bazhen", true)];
  const grounds = [page, ...others.slice(0, 1)].flatMap((looks) => Object.values(looks.grounds));
  expect(new Set(grounds).size).toBe(4);
  for (const ground of grounds) expect(ground).toMatch(/^#[\da-f]{6}$/);
  expect(others[1]?.light["lineColor"]).not.toBe(page.light["lineColor"]);
  for (const colour of [...Object.values(page.light), ...Object.values(page.dark)]) {
    expect(String(colour)).toMatch(/^(?:true|false|#[\da-f]{6}(?:,#[\da-f]{6})*)$/);
  }
});
