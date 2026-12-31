// @vitest-environment happy-dom
import { afterEach, describe, expect, it, vi } from "vitest";
import { beyond, isBelow, isInSight, isTall, putOn, readOn, stopIn, stopsIn } from "./stops.ts";
import { followPresses } from "../terminal-focus.ts";

afterEach(() => {
  document.body.replaceChildren();
  vi.restoreAllMocks();
});

/** A new element of `tag` with `attributes`, holding `inner`. */
function made(tag: string, attributes: Record<string, string>, ...inner: (Node | string)[]) {
  const element = document.createElement(tag);
  for (const [name, value] of Object.entries(attributes)) element.setAttribute(name, value);
  element.append(...inner);
  return element;
}

function get(selector: string): HTMLElement {
  const found = document.querySelector<HTMLElement>(selector);
  if (found === null) throw new Error(`no ${selector}`);
  return found;
}

const nameOf = (on: unknown) => (on instanceof HTMLElement ? on.id || on.dataset["stop"] : null);

/** A pane 300 high of two parts; the second is `height` high. */
function page(height = 100): HTMLElement {
  const part = (id: string, ...inner: Node[]) =>
    made("li", { id, "data-part": "", tabindex: "-1" }, ...inner);
  const [first, second] = [
    part("a", made("a", { href: "/x" }, "x"), made("button", { "data-stop": "play" }, "p")),
    part(
      "b",
      made("button", {}, "unnamed"),
      made("button", { "data-stop": "off", disabled: "" }, "o"),
      made("button", { "data-stop": "save" }, "s"),
    ),
  ];
  const pane = made("div", { class: "bz-scroll-pane" }, first, second);
  document.body.replaceChildren(pane);
  Object.defineProperty(pane, "clientHeight", { value: 300 });
  Object.defineProperty(second, "clientHeight", { value: height });
  pane.getBoundingClientRect = () => new DOMRect(0, 0, 100, 300);
  return pane;
}

describe("the stops of a part", () => {
  it("are what is named and any link, in the order drawn, less what is disabled", () => {
    page();
    const names = stopsIn(document.body).map((stop) => stop.textContent);
    expect([names, stopIn(get("#b"), "off"), stopIn(get("#b"), "save")?.textContent]).toEqual([
      ["x", "p", "s"],
      undefined,
      "s",
    ]);
  });

  it("follow one another both ways, and end at either end", () => {
    page();
    const all = stopsIn(document.body);
    const from = get("[data-stop=play]");
    const go = (on: HTMLElement, by: 1 | -1) => beyond(all, on, by)?.textContent;
    expect([go(from, 1), go(from, -1), go(get("#b"), -1), go(get("[data-stop=save]"), 1)]).toEqual([
      "s",
      "x",
      "p",
      undefined,
    ]);
  });

  it("bring all of their part in sight, but only themselves where it is too tall", () => {
    const seen = [100, 400].map((height) => {
      page(height);
      const into = vi.spyOn(Element.prototype, "scrollIntoView").mockImplementation(() => {});
      putOn(get("[data-stop=save]"));
      putOn(get("#b"));
      const shown = into.mock.contexts.map((on, at) => [nameOf(on), into.mock.calls[at]?.[0]]);
      into.mockRestore();
      return [isTall(get("#b")), document.activeElement === get("#b"), shown];
    });
    const nearest = { block: "nearest" };
    expect(seen).toEqual([
      [
        false,
        true,
        [
          ["b", nearest],
          ["b", nearest],
        ],
      ],
      [
        true,
        true,
        [
          ["save", nearest],
          ["b", { block: "start" }],
        ],
      ],
    ]);
  });

  it("are seen with focus on them after a key, and after a click as the browser has it", () => {
    page();
    const stop = followPresses();
    const focus = vi.spyOn(HTMLElement.prototype, "focus");
    for (const type of ["keydown", "pointerdown"]) {
      window.dispatchEvent(new KeyboardEvent(type, { key: "i", code: "KeyI", ctrlKey: true }));
      putOn(get("#b"));
    }
    stop();
    const given = focus.mock.calls;
    focus.mockRestore();
    expect(given).toEqual([
      [{ preventScroll: true, focusVisible: true }],
      [{ preventScroll: true }],
    ]);
  });

  it("are in sight where a part or a text box shows some of itself, and a button all", () => {
    page();
    get("#b").append(made("textarea", { id: "words" }));
    const seen = ["#words", "#b", "[data-stop=save]"].map((selector) =>
      [280, 301].map((top) => {
        const on = get(selector);
        on.getBoundingClientRect = () => new DOMRect(0, top, 10, 400);
        return isInSight(on);
      }),
    );
    expect(seen).toEqual([
      [true, false],
      [true, false],
      [false, false],
    ]);
  });

  it("scroll into sight with what fits around them, and by themselves where their part holds the pane", () => {
    page(400);
    const [save, pane] = [get("[data-stop=save]"), get(".bz-scroll-pane")];
    const question = made("div", { id: "question" });
    save.replaceWith(question);
    question.append(save);
    const more = made("button", { id: "more", "data-stop": "more" });
    const list = made("div", {}, made("div", { style: "display: contents" }, more));
    Object.defineProperty(list, "clientHeight", { value: 900 });
    pane.append(list);
    document.body.append(made("section", { "data-part": "" }, pane));
    const into = vi.spyOn(Element.prototype, "scrollIntoView").mockImplementation(() => {});
    putOn(save);
    putOn(more);
    expect(into.mock.contexts.map(nameOf)).toEqual(["question", "more"]);
  });

  it("are below what is in sight past the pane's edge, and the pane reads on by most of its height", () => {
    const pane = page();
    const stop = get("[data-stop=save]");
    const below = [-9, 0, 290, 299, 301].map((top) => {
      stop.getBoundingClientRect = () => new DOMRect(0, top, 10, 10);
      return [isBelow(stop), isInSight(stop)];
    });
    const by = vi.fn<(to?: ScrollToOptions) => void>();
    Object.assign(pane, { scrollBy: by });
    readOn(stop, 1);
    readOn(stop, -1);
    expect([below, by.mock.calls]).toEqual([
      [
        [false, false],
        [false, true],
        [false, true],
        [false, false],
        [true, false],
      ],
      [[{ top: 255 }], [{ top: -255 }]],
    ]);
  });
});
