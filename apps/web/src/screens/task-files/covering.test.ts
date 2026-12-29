// @vitest-environment happy-dom
import { describe, expect, it } from "vitest";
import { type Covering, coveringIn } from "./covering.ts";

/** How much of the option in `text` takes a press, in a page styled by `style`. */
function coverOf(text: string, style = "") {
  const page = new DOMParser().parseFromString(`<style>${style}</style>${text}`, "text/html");
  const option = page.querySelector("[data-option]");
  if (option === null) throw new Error("no option");
  return coveringIn(page).of(option, option);
}

/** The cover of the option `start` stands in, with its ring there. */
const coverFrom = (of: Covering["of"], start: Element) =>
  of(start.closest("[data-option]") ?? start, start);

const PRE = '<div data-option="A"><pre class="code">long</pre></div>';

describe("how much of an option takes a press", () => {
  it.each([
    ["words alone", '<div data-option="A"><p>words</p></div>', "p { overflow: hidden }"],
    [
      "one beside what scrolls",
      `<div data-option="A">a</div><pre>long</pre>`,
      "pre{overflow:auto}",
    ],
    ["one that scrolls itself", '<div data-option="A">a</div>', "div { overflow: auto }"],
    ["one where nothing scrolls", PRE, ".other { overflow: auto }"],
    ...["relative", "absolute", "fixed", "sticky"].map((position) => [
      `one whose position is ${position}`,
      '<div data-option="A">a</div>',
      `div { position: ${position} }`,
    ]),
    ["one that says so itself", '<div data-option="A" style="position: relative">a</div>', ""],
  ])("is all of %s", (_, text, style) => {
    expect(coverOf(text, style)).toBe("whole");
  });

  it.each([
    ["scrolls by a rule", PRE, ".code { overflow-x: auto }"],
    ["scrolls by its own style", '<div data-option="A"><p style="overflow: auto">a</p></div>', ""],
    ["scrolls on some screens", PRE, "@media (width < 1px) { pre { overflow: scroll } }"],
    ["opens", '<div data-option="A"><details><summary>More</summary>a</details></div>', ""],
    ["it is and opens", '<details data-option="A"><summary>More</summary>a</details>', ""],
  ])("is the ring where what %s", (_, text, style) => {
    expect(coverOf(text, style)).toBe("ring");
  });

  it.each([
    ["is laid out by what is around it", ".row { display: contents }"],
    ["can't be a place of its own", "* { position: static }"],
    ["takes back all that is said of it", ".row { all: unset }"],
    ["is styled by where it stands", "@scope (.row) { :scope { display: contents } }"],
    ["has more style than is read", "p { color: red } ".repeat(20_000)],
    ["is styled by what it holds, which takes long to find", "div:has(p) { overflow: auto }"],
  ])("is the ring, which shows it too, where the option %s", (_, style) => {
    expect(coverOf('<div class="row" data-option="A"><p>a</p></div>', style)).toBe("alone");
  });

  it("is the ring where that stands in something with a place of its own", () => {
    const text = '<div data-option="A"><b style="position: relative">A</b><i>why</i></div>';
    const page = new DOMParser().parseFromString(text, "text/html");
    const { of } = coveringIn(page);
    const covers = [...page.querySelectorAll("div > *")].map((start) => coverFrom(of, start));
    expect(covers).toEqual(["alone", "whole"]);
  });

  it("is the ring where an element's own style is more than is read", () => {
    const own = `<p style="${"color: red; ".repeat(30_000)}">b</p>`;
    expect(coverOf(`<div data-option="A">a</div>${own}`)).toBe("alone");
  });

  it("is told of each option apart, and of one around another", () => {
    const text =
      '<div data-option="A"><div data-option="B"><pre>b</pre></div></div><p data-option="C">c</p>';
    const style = "<style>pre { overflow: auto }</style>";
    const page = new DOMParser().parseFromString(`${style}${text}`, "text/html");
    const { of } = coveringIn(page);
    const covers = [...page.querySelectorAll("[data-option]")].map((one) => of(one, one));
    expect(covers).toEqual(["ring", "ring", "whole"]);
  });
});
