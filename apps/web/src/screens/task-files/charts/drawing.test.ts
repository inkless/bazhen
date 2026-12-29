import { describe, expect, it } from "vitest";
import { draw, serve } from "./drawing.ts";
import { type Ask, MOST_PICTURE, MOST_TEXT, READY } from "./drawing-says.ts";
import { isPlain } from "./plain.ts";

const light = { background: "#ffffff", primaryColor: "#eeeeee", primaryTextColor: "#111111" };
const dark = { background: "#000000", primaryColor: "#222222", primaryTextColor: "#fefefe" };
const asked = (text: string, more: Partial<Ask> = {}): Ask => ({
  id: 7,
  text,
  light,
  dark,
  room: null,
  ...more,
});
/** What is drawn of `text`; anything else fails the test by name. */
async function drawn(text: string, more?: Partial<Ask>) {
  const answer = await draw(asked(text, more));
  if (answer.is !== "drawn") throw new Error(JSON.stringify(answer));
  return answer;
}

const WIDE = `flowchart LR\n${Array.from({ length: 12 }, (_, i) => `n${i}[Step ${i}] --> n${i + 1}`).join("\n")}`;

/** A flowchart of `count` lines, whose text is far shorter than its picture. */
const lines = (count: number) =>
  `flowchart TD\n${Array.from({ length: count }, (_, i) => `n${i}[Step ${i}] --> n${i + 1}`).join("\n")}`;

describe("a chart as the worker draws it", () => {
  it("is drawn in each scheme's colours, with its kind and its words", async () => {
    const chart = await drawn('flowchart LR\n A["Is a < b & c?"] --> B[Yes]');
    expect([chart.light.includes("#eeeeee"), chart.light.includes("#222222")]).toEqual([
      true,
      false,
    ]);
    expect([chart.dark.includes("#eeeeee"), chart.dark.includes("#222222")]).toEqual([false, true]);
    expect([chart.id, chart.kind, chart.words]).toEqual([7, "flowchart-v2", "Is a < b & c?, Yes"]);
  });

  it("is arranged from top to bottom where it would be under 60% of its size", async () => {
    const asWritten = await drawn(WIDE);
    const fits = await drawn(WIDE, { room: Math.ceil(asWritten.width * 0.6) });
    const anew = await drawn(WIDE, { room: 360 });
    expect([fits.width, fits.height]).toEqual([asWritten.width, asWritten.height]);
    expect([anew.width <= 360, anew.height > anew.width]).toEqual([true, true]);
    expect([fits.written, anew.written]).toEqual([asWritten.width, asWritten.width]);
  });

  it("is arranged so in a place as wide as a computer's too", async () => {
    const chart = await drawn(WIDE, { room: 800 });
    expect([chart.width <= 800, chart.height > chart.width]).toEqual([true, true]);
    expect(chart.written).toBe((await drawn(WIDE)).width);
    // One that fits it by itself stays as it is.
    const gantt = "gantt\n dateFormat YYYY-MM-DD\n One :a, 2026-01-01, 90d\n Two :b, after a, 90d";
    const [asWritten, fitted] = [await drawn(gantt), await drawn(gantt, { room: 660 })];
    expect([asWritten.width > 1100, fitted.width]).toEqual([true, 660]);
  });

  it.each([
    ["a line that moves", " e@--> B\n e@{ animate: true }", 'stroke-dasharray="9,5"'],
    ["dashes in a unit", "--> B\n linkStyle 0 stroke-dasharray: 5px 3px", 'stroke-dasharray="5 3"'],
    ["dashes too short", "--> B\n linkStyle 0 stroke-dasharray: 0.2 9", '<path d="M'],
  ])("is drawn still, and passes the check, with %s", async (_, line, has) => {
    const { light: svg } = await drawn(`flowchart LR\n A ${line}`);
    expect([isPlain(svg), svg.includes(has)]).toEqual([true, true]);
  });

  it("has no address of its text, and no more of its words than is said of it", async () => {
    const chart = await drawn(
      `flowchart LR\n A[${"a".repeat(400)}] --> B\n click A "https://e.example" "Open"`,
    );
    expect([chart.light.includes("e.example"), chart.words.length]).toEqual([false, 300]);
  });

  it("is too large where its picture is, though its text isn't", async () => {
    const fits = await drawn(lines(300));
    expect(fits.light.length).toBeLessThan(MOST_PICTURE);
    expect(await draw(asked(lines(900)))).toEqual({ is: "too-large", id: 7 });
  });

  it("has its mistake named with its line", async () => {
    expect(await draw(asked("flowchart LR\n A --> B\n B --> ["))).toEqual({
      is: "mistake",
      id: 7,
      message: expect.stringMatching(/^[^\n]+$/),
      line: 3,
    });
  });

  it("is too large over the most characters, or lines between its parts, whatever its text sets", async () => {
    const loosened = '%%{init: {"maxEdges": 999999, "maxTextSize": 999999}}%%\nflowchart LR\n';
    const all = Array.from({ length: 80 }, (_, i) => `a${i}`).join(" & ");
    const long = loosened + "A-->B\n".repeat(MOST_TEXT / 6);
    const dense = `${loosened}${all} --> ${all.replaceAll("a", "b")}`;
    expect([await draw(asked(long)), await draw(asked(dense))]).toEqual([
      { is: "too-large", id: 7 },
      { is: "too-large", id: 7 },
    ]);
  });
});

const nobody = () => {};

it("a worker says that it is ready, and answers what it is asked", async () => {
  const said: unknown[] = [];
  let ask: (one: Ask) => void = nobody;
  serve({ hear: (heard) => (ask = heard), say: (what) => said.push(what) });
  expect(said).toEqual([READY]);
  ask(asked('pie\n "a" : 1'));
  await expect.poll(() => said.slice(1)).toEqual([expect.objectContaining({ is: "drawn", id: 7 })]);
});
