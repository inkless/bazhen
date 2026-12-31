// @vitest-environment happy-dom
import { afterEach, describe, expect, it, vi } from "vitest";
import { beyond, isAway, isBelow, isTall, putOn, readOn, stopIn, stopsIn } from "./stops.ts";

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

  it("are below what is in sight past the pane's edge, and the pane reads on by most of its height", () => {
    const pane = page();
    const stop = get("[data-stop=save]");
    const below = [-11, -9, 299, 301].map((top) => {
      stop.getBoundingClientRect = () => new DOMRect(0, top, 10, 10);
      return [isBelow(stop), isAway(stop)];
    });
    const by = vi.fn<(to?: ScrollToOptions) => void>();
    Object.assign(pane, { scrollBy: by });
    readOn(stop, 1);
    readOn(stop, -1);
    expect([below, by.mock.calls]).toEqual([
      [
        [false, true],
        [false, false],
        [false, false],
        [true, true],
      ],
      [[{ top: 255 }], [{ top: -255 }]],
    ]);
  });
});
