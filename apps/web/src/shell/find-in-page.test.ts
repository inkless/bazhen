// @vitest-environment happy-dom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { FIND_EVENT, LOOK_MS, type Asked, type Told, pageFinder } from "./find-in-page.ts";

/** What watches the size of a document, which this page doesn't lay out. */
let resized = () => {};
class Sizes {
  constructor(hears: () => void) {
    resized = hears;
  }
  observe() {}
  disconnect() {
    resized = () => {};
  }
}

beforeEach(() => {
  vi.useFakeTimers();
  vi.stubGlobal("ResizeObserver", Sizes);
  vi.spyOn(document, "hasFocus").mockReturnValue(true);
});
afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  document.body.replaceChildren();
});

const ask = (detail: Asked) => window.dispatchEvent(new CustomEvent(FIND_EVENT, { detail }));

function made(name: string, id = ""): HTMLElement {
  const one = document.createElement(name);
  one.id = id;
  return one;
}
function focusable(id: string): HTMLElement {
  const one = made("div", id);
  one.tabIndex = -1;
  return one;
}
const find = (selector: string) => {
  const found = document.querySelector<HTMLElement>(selector);
  if (found === null) throw new Error(`the page has no ${selector}`);
  return found;
};

/** A page with a list of agents, a terminal, and a document `width` px wide that can be searched. */
function page(width = 800) {
  const root = made("div", "root");
  const main = made("main");
  const section = made("section");
  const away = made("aside");
  away.inert = true;
  root.append(made("nav"), main);
  main.append(focusable("term"), away, section);
  section.append(made("header"), focusable("pane"));
  document.body.append(root, made("div", "over"));
  const line = made("style");
  line.textContent = "[data-finds] { margin-top: 56px; }";
  document.body.append(line);
  const pane = find("#pane");
  const size = { width };
  vi.spyOn(pane, "getBoundingClientRect").mockImplementation(
    () => new DOMRect(300, pane.hasAttribute("data-finds") ? 156 : 100, size.width, 500),
  );
  const finder = pageFinder(window);
  const withdraw = finder.offer(pane);
  const told: Told[] = [];
  const wait = () => ask({ is: "wait", tell: (what) => void told.push(what) });
  wait();
  return {
    finder,
    pane,
    size,
    withdraw,
    told,
    wait,
    /** What is out of reach, by its name. */
    apart: () =>
      [...document.querySelectorAll<HTMLElement>("*")]
        .filter((one) => one.inert)
        .map((one) => one.id || one.localName),
  };
}

/** What of the page above is somebody else's to let back. */
const BEFORE = ["aside"];

describe("a page whose words are searched", () => {
  it("says so where the document that the bar was asked for never comes", async () => {
    const { finder, withdraw, told } = page();
    const said = vi.spyOn(console, "error").mockReturnValue();
    withdraw();
    const [drawn, inItsPlace] = [finder.expect(), finder.expect()];
    finder.open();
    drawn();
    await Promise.resolve();
    const before = said.mock.calls.length;
    inItsPlace();
    await Promise.resolve();
    expect([told, before, said.mock.calls]).toEqual([
      [],
      0,
      [["The bar that finds words didn't open: the document it was asked for never came."]],
    ]);
  });

  it("opens once the document comes that it was asked for, where the person is still there", () => {
    const { finder, pane, withdraw, told, wait } = page();
    withdraw();
    pane.focus();
    finder.open();
    find("#term").focus();
    finder.offer(pane)();
    const elsewhere = [...told];
    finder.open();
    pane.focus();
    finder.offer(pane);
    wait();
    expect([elsewhere, told.map(({ is }) => is)]).toEqual([[], ["open"]]);
  });

  it("has all but the document out of reach for a search, and lets back only what it took", () => {
    const { finder, apart } = page();
    const before = apart();
    finder.open();
    ask({ is: "look" });
    const during = apart();
    ask({ is: "looked" });
    finder.stop();
    expect([before, during, apart()]).toEqual([
      BEFORE,
      ["nav", "term", "aside", "header", "over", "style"],
      BEFORE,
    ]);
  });

  it("can be pressed again though the app never says that its search is over", () => {
    const { finder, apart } = page();
    finder.open();
    ask({ is: "look" });
    vi.advanceTimersByTime(LOOK_MS);
    expect(apart()).toEqual(BEFORE);
    finder.stop();
  });

  it.each<[string, (now: ReturnType<typeof page>) => void]>([
    ["the document goes", ({ withdraw }) => withdraw()],
    ["the bar goes", () => void ask({ is: "done", hadKeyboard: false })],
    ["the page stops listening", ({ finder }) => finder.stop()],
  ])("can be pressed again once %s in the middle of a search", (_what, happens) => {
    const now = page();
    now.finder.open();
    ask({ is: "look" });
    happens(now);
    expect(now.apart()).toEqual(BEFORE);
    now.finder.stop();
  });

  it("puts nothing out of reach where the bar isn't open", () => {
    const { finder, apart } = page();
    ask({ is: "look" });
    expect(apart()).toEqual(BEFORE);
    finder.stop();
  });

  it("tells the app where the bar goes: at the right over a wide document, on a line of its own over a narrow one", () => {
    const { finder, pane, size, told, wait } = page(800);
    finder.open();
    const isWide = !pane.hasAttribute("data-finds");
    size.width = 400;
    resized();
    wait();
    expect([isWide, told]).toEqual([
      true,
      [
        { is: "open", x: 730, y: 100, width: 364 },
        { is: "moved", x: 300, y: 100, width: 400 },
      ],
    ]);
    expect(pane.hasAttribute("data-finds")).toBe(true);
    finder.stop();
    expect(pane.hasAttribute("data-finds")).toBe(false);
  });

  it("keeps for the app what it couldn't tell it yet, and only the newest", () => {
    const { finder, size, told, wait, withdraw } = page();
    finder.open();
    finder.open();
    size.width = 700;
    resized();
    wait();
    withdraw();
    wait();
    expect(told.slice(1)).toEqual([{ is: "open", x: 630, y: 100, width: 364 }, { is: "gone" }]);
    finder.stop();
  });

  it("gives the focus back to what had it, once the page has the keyboard again", () => {
    const { finder } = page();
    find("#term").focus();
    finder.open();
    const during = document.activeElement?.localName;
    vi.spyOn(document, "hasFocus").mockReturnValue(false);
    ask({ is: "done", hadKeyboard: true });
    const early = document.activeElement?.localName;
    window.dispatchEvent(new Event("focus"));
    expect([during, early, document.activeElement?.id]).toEqual(["body", "body", "term"]);
    finder.stop();
  });

  it("gives the focus to the document where what had it is gone", () => {
    const { finder } = page();
    find("#term").focus();
    finder.open();
    find("#term").remove();
    ask({ is: "done", hadKeyboard: true });
    expect(document.activeElement?.id).toBe("pane");
    finder.stop();
  });

  it("takes the focus back from the document's frame, where a search leaves it", () => {
    const { finder, pane } = page();
    pane.append(focusable("frame"));
    find("#term").focus();
    finder.open();
    find("#frame").focus();
    ask({ is: "done", hadKeyboard: true });
    expect(document.activeElement?.id).toBe("term");
    finder.stop();
  });

  it("leaves the focus where the person put it, and where something else has it", () => {
    const { finder, pane } = page();
    find("#term").focus();
    finder.open();
    pane.focus();
    ask({ is: "done", hadKeyboard: false });
    const persons = document.activeElement?.id;
    find("#over").tabIndex = -1;
    finder.open();
    find("#over").focus();
    ask({ is: "done", hadKeyboard: true });
    expect([persons, document.activeElement?.id]).toEqual(["pane", "over"]);
    finder.stop();
  });

  it.each<[string, (finder: ReturnType<typeof page>["finder"]) => void]>([
    ["asks for the bar again there", (finder) => finder.open()],
    ["goes to the bar from there by a press on it", () => void ask({ is: "left" })],
  ])("gives the focus back to where the person went meanwhile, who %s", (_how, goes) => {
    const { finder, pane } = page();
    pane.focus();
    finder.open();
    find("#term").focus();
    goes(finder);
    const during = document.activeElement?.localName;
    ask({ is: "done", hadKeyboard: true });
    expect([during, document.activeElement?.id]).toEqual(["body", "term"]);
    finder.stop();
  });

  it("gives a terminal the person went to its focus again after a search", () => {
    const { finder } = page();
    finder.open();
    find("#term").focus();
    ask({ is: "look" });
    // As the browser does to what is out of reach.
    find("#term").blur();
    ask({ is: "looked" });
    expect(document.activeElement?.id).toBe("term");
    finder.stop();
  });

  it("forgets what had the focus once the person was elsewhere as the bar went", () => {
    const { finder, pane } = page();
    find("#term").focus();
    finder.open();
    ask({ is: "done", hadKeyboard: false });
    finder.open();
    ask({ is: "done", hadKeyboard: true });
    expect(document.activeElement).toBe(pane);
    finder.stop();
  });

  it("closes the bar as a dialog opens over the page", async () => {
    const { finder, told, wait } = page();
    finder.open();
    wait();
    find("#root").inert = true;
    find("#root").setAttribute("inert", "");
    await Promise.resolve();
    expect(told.at(-1)).toEqual({ is: "gone" });
    finder.stop();
  });

  it("opens from a dialog once that is gone, and goes back to what had the focus before it", async () => {
    const { finder, told } = page();
    find("#root").setAttribute("aria-hidden", "true");
    finder.open();
    const during = told.length;
    find("#root").removeAttribute("aria-hidden");
    await Promise.resolve();
    find("#term").focus();
    vi.advanceTimersByTime(100);
    ask({ is: "done", hadKeyboard: true });
    expect([during, told.length, document.activeElement?.id]).toEqual([0, 1, "term"]);
    finder.stop();
  });

  it("can find only once an app that searches has asked", () => {
    const finder = pageFinder(window);
    const heard = vi.fn<() => void>();
    finder.subscribe(heard);
    const before = finder.canFind();
    ask({ is: "wait", tell: () => undefined });
    ask({ is: "wait", tell: () => undefined });
    expect([before, finder.canFind(), heard.mock.calls.length]).toEqual([false, true, 1]);
    finder.stop();
  });
});
