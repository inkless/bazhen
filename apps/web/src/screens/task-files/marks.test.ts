// @vitest-environment happy-dom
import type { PageDecision } from "@bazhen/protocol/web";
import { describe, expect, it } from "vitest";
import { framed } from "./framed.ts";
import { type Press, marksOf } from "./marks.ts";

/** What the daemon reads of a decision: each option as its label, or its label and what it means. */
const decision = (number: number, question: string, ...options: (string | [string, string])[]) => ({
  number,
  question,
  shown: `shown-${number}`,
  options: options.map((option) => {
    const [label, why] = typeof option === "string" ? [option, null] : option;
    return { label, why, recommended: false };
  }),
});

/** The page `text` as it is drawn once `decisions` are marked in it. */
function markedIn(text: string, decisions: readonly PageDecision[], inFrames = false) {
  const marks = marksOf(decisions, "1-2", inFrames);
  const html = framed(text, undefined, undefined, undefined, marks.ours) ?? "";
  const page = new DOMParser().parseFromString(html, "text/html");
  const links = [...page.querySelectorAll<HTMLAnchorElement>("a[href]")];
  const pressOf = (link: Element) => marks.presses.get(link.getAttribute("href") ?? "");
  return { marks, page, links, pressOf };
}

/** Each press there is in the page, in short, and the element its link stands in. */
const placesOf = ({ links, pressOf }: ReturnType<typeof markedIn>) =>
  links.map((link) => [short(pressOf(link)), link.parentElement?.localName]);
const short = (press: Press | undefined) =>
  press?.is === "option" ? `${press.number} ${press.label}` : press?.number;

const YES_NO = '<p data-option="Yes: at once (recommended)">Yes</p><p data-option="No">No</p>';
const ask = (question: string) => `<h2 data-decision="${question}">${question}</h2>`;

describe("the app's marks in a page", () => {
  it("has a number after each question and a ring before each option", () => {
    const drawn = markedIn(`${ask("One?")}${YES_NO}`, [
      decision(1, "One?", ["Yes", "at once"], "No"),
    ]);
    expect(placesOf(drawn)).toEqual([
      [1, "h2"],
      ["1 Yes", "p"],
      ["1 No", "p"],
    ]);
    expect(drawn.page.querySelector("h2")?.textContent).toBe("One?\u00a0\u20601");
    const [first] = drawn.page.querySelectorAll("p");
    expect(first?.lastChild?.textContent).toBe("Yes");
    expect(first?.firstElementChild?.nextElementSibling).toBe(drawn.links[1]);
  });

  it("tells what an option was when it was drawn, which is what a press on it picks", () => {
    const { links, pressOf } = markedIn(`${ask("One?")}${YES_NO}`, [
      decision(1, "One?", ["Yes", "at once"], "No"),
    ]);
    expect(links.map(pressOf)[2]).toEqual({
      is: "option",
      number: 1,
      label: "No",
      shown: "shown-1",
    });
  });

  it("marks no decision that asks something else by now, and still the ones after it", () => {
    const text = `${ask("One, then?")}${YES_NO}${ask(" Two\n?")}${YES_NO}`;
    const options = [["Yes", "at once"], "No"] as [[string, string], string];
    const drawn = markedIn(text, [
      decision(1, "One?", ...options),
      decision(2, "Two ?", ...options),
    ]);
    expect(placesOf(drawn)).toEqual([
      [2, "h2"],
      ["2 Yes", "p"],
      ["2 No", "p"],
    ]);
  });

  it.each([
    ["other words", "Yes", "Never"],
    ["another meaning", ["Yes", "next week"] as [string, string], "No"],
    ["one more", ["Yes", "at once"] as [string, string], "No", "Later"],
  ])("lets no option be pressed where the page has %s for it", (_, ...options) => {
    const drawn = markedIn(`${ask("One?")}${YES_NO}`, [decision(1, "One?", ...options)]);
    expect(placesOf(drawn)).toEqual([[1, "h2"]]);
  });

  it("marks no decision that isn't drawn", () => {
    const text = `<iframe data-decision=A></iframe>${ask("B")}${YES_NO}`;
    const drawn = markedIn(text, [
      decision(1, "A", "x", "y"),
      decision(2, "B", ["Yes", "at once"], "No"),
    ]);
    expect(placesOf(drawn).map(([press]) => press)).toEqual([2, "2 Yes", "2 No"]);
  });

  it.each([
    ["the heading of a part", "<section data-decision=Q><h3>Q</h3><p>why</p></section>", "h3"],
    ["the first cell of a row", "<table><tr data-decision=Q><td>a<td>b</table>", "td"],
    ["the first item of a list", "<ul data-decision=Q><li>a</li><li>b</li></ul>", "li"],
    ["what is around a picture", "<div><img data-decision=Q></div>", "div"],
    ["what is around a link", '<div><a data-decision=Q href="b.html">a</a></div>', "div"],
  ])("has the number in %s", (_, text, name) => {
    const drawn = markedIn(`${text}${YES_NO}`, [decision(1, "Q", ["Yes", "at once"], "No")]);
    expect(placesOf(drawn)[0]).toEqual([1, name]);
  });

  it.each([
    [
      "a row's first cell",
      "<table><tr data-option=a><td>a<td>b<tr data-option=b><td>c</table>",
      "td",
    ],
    [
      "the heading it begins with",
      "<div data-option=a><h3>a</h3>x</div><p data-option=b>b</p>",
      "h3",
    ],
    [
      "itself, where words come first",
      "<div data-option=a>x<p>a</p></div><p data-option=b>b</p>",
      "div",
    ],
    [
      "what is around a button",
      "<div><button data-option=a>a</button></div><p data-option=b>b</p>",
      "div",
    ],
    [
      "the summary of details, which show no more while they are closed",
      "<details data-option=a><summary>a</summary>why</details><p data-option=b>b</p>",
      "summary",
    ],
    [
      "the first of what is laid out one by one, whose place it would take",
      '<div data-option=a style="display: grid"><b>a</b><i>why</i></div><p data-option=b>b</p>',
      "b",
    ],
  ])("has the ring in %s", (_, text, name) => {
    const drawn = markedIn(`${ask("Q")}${text}`, [decision(1, "Q", "a", "b")]);
    expect(placesOf(drawn)[1]).toEqual(["1 a", name]);
  });

  it("gives each link a frame of its own where a press is seen by that, in their order", () => {
    const text = `${ask("One?")}${YES_NO}`;
    const { page, links, marks } = markedIn(
      text,
      [decision(1, "One?", ["Yes", "at once"], "No")],
      true,
    );
    const names = [...page.querySelectorAll("iframe")].map(({ name }) => name);
    expect(names).toEqual([...links.map((link) => link.target), ""]);
    expect(marks.ours.links.map(({ frame }) => frame)).toEqual(names.slice(0, -1));
  });

  it("has every place the app can send the page to, once, and none that is seen but a decision's", () => {
    const { page, marks } = markedIn(`${ask("One?")}${YES_NO}`, [
      decision(1, "One?", ["Yes", "at once"], "No"),
    ]);
    const { placeOf, handAt } = marks;
    const places = [placeOf(1, null), placeOf(1, "words"), placeOf(1, 1), placeOf(1, 2)];
    const all = [...places, handAt(1, false), handAt(1, true)];
    expect(all.map((id) => page.querySelectorAll(`#${id}`).length)).toEqual([1, 1, 1, 1, 1, 1]);
    const isHidden = (id: string) =>
      page.getElementById(id)?.matches('[data-bz-1-2~="place"]') === true;
    expect(all.map(isHidden)).toEqual([true, true, true, true, true, false]);
  });

  it("changes nothing of a page that asks nothing", () => {
    expect(marksOf([], "1-2", true).ours).toMatchObject({ style: "", links: [] });
    const text = "<p>Hi</p>";
    expect(framed(text, undefined, undefined, undefined, marksOf([], "1-2", true).ours)).toBe(
      framed(text),
    );
  });
});
