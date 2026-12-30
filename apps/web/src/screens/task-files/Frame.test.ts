// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, type MockInstance, vi } from "vitest";
import { LinksTaken, isAnyOver } from "../../shell/router.tsx";
import type { Decision } from "./answering.ts";
import { fileRoute } from "./folder.ts";
import { Frame } from "./Frame.tsx";
import type { Press } from "./marks.ts";
import { type InPage, type InPages, marked } from "./pictures.ts";
import type { Shown } from "./showing.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

let root: Root;
let element: HTMLElement;
beforeEach(() => {
  element = document.createElement("div");
  root = createRoot(element);
  vi.stubGlobal("CSS", { supports: () => false, escape: String });
});
afterEach(() => {
  act(() => root.unmount());
  vi.unstubAllGlobals();
  window.history.replaceState(null, "", "/");
});

const ROUTES = new Map(
  ["tasks/b/two.html", "tasks/b/cart.png"].map((address) => [address, fileRoute({ address })]),
);
const page = (text: string, path = "x.html") => {
  const made = marked(
    text,
    path,
    (one) => one.endsWith(".png"),
    (to) => ROUTES.get(to),
  );
  if (made === undefined) throw new Error("it isn't drawn");
  return made;
};
/** Gives the app time to look at the frames of a page's marks. */
const look = () => act(() => new Promise((done) => setTimeout(done, 60)));
/** Gives it time to send the page to all its places. */
const settled = () => act(() => new Promise((done) => setTimeout(done, 200)));
/** A page that asks for two decisions, marked by the app. */
const asking = (inFrames = false) => {
  const asked = ["Go?", "When?"].map((question, n) => ({
    number: n + 1,
    question,
    shown: `${n + 1}`,
    options: [],
  }));
  const text = "<h2 data-decision='Go?'>Go</h2><h2 data-decision='When?'>When</h2>";
  const made = marked(
    text,
    "x.html",
    () => false,
    () => undefined,
    () => null,
    asked,
    "1-2",
    inFrames,
  );
  if (made === undefined) throw new Error("it isn't drawn");
  return made;
};
const LINKED = page('<a href="b/two.html#end">two</a><a href="gone.html">gone</a>', "tasks/x.html");
const TWO_AT = `${window.location.origin}/notebook/tasks/b/two.html`;
/** Tells the app the browser blocked a frame's way to `blockedURI`, and gives it time to go on. */
const block = async (blockedURI: string) => {
  const event = Object.assign(new Event("securitypolicyviolation"), { blockedURI });
  await act(async () => {
    document.dispatchEvent(event);
    await new Promise((done) => setTimeout(done, 150));
  });
  return window.location.pathname;
};
const TWO = page('<img src="a.png"><img src="b.png">');
const shown = (text: string, type = "image/png"): InPage => ({
  is: "shown",
  blob: new Blob([text], { type }),
  url: "blob:x",
  image: new Image(),
});
const draw = async (made: typeof TWO, pictures: InPages | undefined, path = "x.html") => {
  await act(async () => root.render(createElement(Frame, { page: made, path, pictures })));
  // A FileReader answers in a task of its own.
  await act(() => new Promise((done) => setTimeout(done, 50)));
};
const frame = () => element.querySelector("iframe");
/** A page with one chart, drawn or not yet. */
const charted = (
  isDrawn: boolean,
  written = "pie",
  word = "word",
  asked: readonly Decision[] = [],
) => {
  const blob = new Blob(["S"], { type: "image/svg+xml" });
  const chart = { is: "drawn", kind: "pie", words: "", written: 9, url: "blob:1", blob } as const;
  const seen = isDrawn ? [{ ...chart, width: 9, height: 9, free: () => {} }] : [];
  const decisions = asked.map(({ question }) => `<h2 data-decision="${question}">${question}</h2>`);
  const text = `${decisions.join("")}<pre class="mermaid">${written}</pre>`;
  const inFrames = asked.length > 0;
  const made = marked(
    text,
    "x.html",
    () => false,
    undefined,
    undefined,
    asked,
    word,
    inFrames,
    seen,
  );
  if (made === undefined) throw new Error("it isn't drawn");
  return made;
};
const CHART_AT = `${window.location.origin}/chart/word/1`;
const large = () => document.querySelectorAll('[role="dialog"]').length;

describe("Frame", () => {
  it("draws a page once its pictures are written into it, and at once where it has none", async () => {
    await draw(TWO, undefined);
    expect([element.textContent, frame()]).toEqual(["Reading its pictures…", null]);
    await draw(
      TWO,
      new Map([
        ["a.png", shown("A")],
        ["b.png", shown("B")],
      ]),
    );
    expect(frame()?.getAttribute("srcdoc")).toContain(
      '<img src="data:image/png;base64,QQ=="><img src="data:image/png;base64,Qg==">',
    );
    expect([element.textContent, frame()?.getAttribute("sandbox")]).toEqual([
      "",
      "allow-popups allow-popups-to-escape-sandbox",
    ]);
    await draw(page("<p>none</p>"), undefined, "y.html");
    expect(frame()?.getAttribute("srcdoc")).toContain("<p>none</p>");
  });

  it("stands while the file's new pictures are read, but never in another file's place", async () => {
    await draw(page("<p>first</p>"), new Map());
    const before = frame();
    await draw(TWO, undefined);
    expect([frame() === before, element.textContent]).toEqual([true, ""]);
    await draw(TWO, undefined, "y.html");
    expect([element.textContent, frame()]).toEqual(["Reading its pictures…", null]);
  });

  it("has only a still copy of what may move where less motion is asked for", async () => {
    vi.stubGlobal("matchMedia", () => Object.assign(new EventTarget(), { matches: true }));
    const both = new Map([
      ["a.png", shown("A", "image/jpeg")],
      ["b.png", shown("B", "image/gif")],
    ]);
    // The second can't be made, so it is left out, not shown moving.
    const copy = vi
      .fn<() => Promise<Blob>>()
      .mockResolvedValueOnce(new Blob(["C"], { type: "image/png" }))
      .mockRejectedValueOnce(new Error("no copy"));
    class Still {
      getContext = () => ({ drawImage: () => undefined });
      convertToBlob = copy;
    }
    vi.stubGlobal("OffscreenCanvas", Still);
    await draw(TWO, both);
    expect(frame()?.getAttribute("srcdoc")).toContain(
      '<img src="data:image/jpeg;base64,QQ=="><img src="data:image/png;base64,Qw==">',
    );
    await draw(TWO, new Map(both));
    expect(frame()?.getAttribute("srcdoc")).toContain(
      '<img src="data:image/jpeg;base64,QQ=="><img src="data:,">',
    );
  });

  it("waits for a page's charts, writes them into it, and has one pressed large over it", async () => {
    await draw(charted(false), undefined);
    expect([element.textContent, frame()]).toEqual(["Drawing its charts…", null]);
    await draw(charted(true), new Map());
    expect(frame()?.getAttribute("srcdoc")).toContain('src="data:image/svg+xml;base64,Uw=="');
    await block(`${CHART_AT}0`);
    expect(large()).toBe(0);
    const steps = window.history.length;
    expect(await block(CHART_AT)).toBe("/");
    expect([large(), window.history.length]).toEqual([1, steps + 1]);
    // One more click may come through before it stands over the page.
    await block(CHART_AT);
    expect([large(), window.history.length]).toEqual([1, steps + 1]);
  });

  it("goes by the charts and links of the page that stands, while the next is made", async () => {
    await draw(charted(true), new Map());
    await draw(charted(false, "pie new"), undefined);
    await block(CHART_AT);
    expect(isAnyOver()).toBe(true);
    await draw(charted(true, "pie new"), new Map());
    expect([large(), isAnyOver()]).toEqual([0, false]);
    await draw(LINKED, new Map());
    await draw(charted(false), undefined);
    expect(await block(TWO_AT)).toBe("/notebook/tasks/b/two.html");
  });

  it("lets a chart that is large go once the page has it no more, and opens another", async () => {
    await draw(charted(true), new Map());
    await block(CHART_AT);
    // It may still come back while the page's charts are drawn.
    await draw(charted(false), undefined);
    expect([large(), isAnyOver()]).toEqual([0, true]);
    await draw(charted(true), new Map());
    expect([large(), isAnyOver()]).toEqual([1, true]);
    await draw(charted(true, "pie new"), new Map());
    expect([large(), isAnyOver()]).toEqual([0, false]);
    await block(CHART_AT);
    expect([large(), isAnyOver()]).toEqual([1, true]);
  });

  it("says how many pictures the page is without", async () => {
    await draw(
      TWO,
      new Map<string, InPage>([
        ["a.png", shown("A")],
        ["b.png", { is: "damaged" }],
      ]),
    );
    expect(element.textContent).toBe(
      "1 picture isn't shown: it is too large or damaged. It is in the list of files.",
    );
    await draw(
      TWO,
      new Map<string, InPage>([
        ["a.png", { is: "too-large" }],
        ["b.png", { is: "damaged" }],
      ]),
    );
    expect(element.textContent).toBe(
      "2 pictures aren't shown: they are too large or damaged. They are in the list of files.",
    );
    expect(frame()?.getAttribute("srcdoc")).toContain('<img src="data:,"><img src="data:,">');
    await draw(
      TWO,
      new Map<string, InPage>([
        ["a.png", { is: "too-large" }],
        ["b.png", { is: "not-picture" }],
      ]),
    );
    expect(element.textContent).toBe("2 pictures aren't shown. They are in the list of files.");
  });

  it("goes to a file its page links to once the browser says it blocked the way there", async () => {
    expect(LINKED.html).toContain(`<a href="${TWO_AT}">two</a><a>gone</a>`);
    await draw(LINKED, new Map());
    const { origin } = window.location;
    const others = [`${origin}/notebook/tasks/gone.html`, `${origin}/settings`, `${TWO_AT}?x`];
    for (const address of [...others, "https://e.example"]) expect(await block(address)).toBe("/");
    expect(await block(TWO_AT)).toBe("/notebook/tasks/b/two.html");
  });

  it("shows in the page what is answered and at hand, in place, and all of it again once it is loaded anew", async () => {
    const made = asking();
    const { placeOf, handAt } = made.marks;
    const gone: string[] = [];
    const drawAt = (now: Shown) => {
      const drawn = { page: made, path: "x.html", pictures: undefined, shown: now };
      return act(async () => root.render(createElement(Frame, drawn)));
    };
    const load = () => act(async () => void frame()?.dispatchEvent(new Event("load")));
    /** The places it was sent to since. */
    const places = async () => {
      await act(() => new Promise((done) => setTimeout(done, 200)));
      return gone.splice(0);
    };
    await drawAt({ picks: new Map([[1, "words"]]), hand: { number: 2, goes: true } });
    const location = { replace: (to: string) => gone.push(to) };
    const inside: { length: number; location: object; 0: object } = { length: 1, location, 0: {} };
    Object.defineProperty(frame(), "contentWindow", { value: inside });
    await load();
    // It was there before the page was: that it is at hand doesn't move the page.
    expect(await places()).toEqual([
      `about:srcdoc#${placeOf(1, "words")}`,
      `about:srcdoc#${handAt(2, false)}`,
    ]);
    const went = { picks: new Map([[1, "words"]] as const), hand: { number: 1, goes: true } };
    await drawAt(went);
    expect(await places()).toEqual([`about:srcdoc#${handAt(1, true)}`]);
    // A browser says so too of a page that only went to a place in itself.
    await load();
    expect(await places()).toEqual([]);
    inside[0] = {};
    await load();
    expect(await places()).toEqual([`about:srcdoc#${placeOf(1, "words")}`]);
  });

  it("tells of a press in a page that still stands by what it asks, and shows no answers to the next", async () => {
    const onPress = vi.fn<(press: Press) => void>();
    const gone: string[] = [];
    const drawAt = (made: typeof TWO, now: Shown, pictures?: InPages) => {
      const drawn = { page: made, path: "x.html", pictures, shown: now, onPress };
      return act(async () => root.render(createElement(Frame, drawn)));
    };
    const before = asking();
    await drawAt(before, { picks: new Map(), hand: null }, new Map());
    await settled();
    const inside = { length: 1, 0: {}, location: { replace: (to: string) => gone.push(to) } };
    Object.defineProperty(frame(), "contentWindow", { value: inside });
    await act(async () => void frame()?.dispatchEvent(new Event("load")));
    // The next has a picture that is still being read.
    await drawAt(TWO, { picks: new Map([[1, 1]]), hand: { number: 1, goes: true } });
    await settled();
    expect(gone).toEqual([]);
    const [address = ""] = before.marks.presses.keys();
    await block(address);
    expect(onPress.mock.calls).toEqual([[{ is: "decision", number: 1, shown: "1" }]]);
  });

  it("tells of a press by the frame the browser emptied for it, once, and takes the step back", async () => {
    const made = asking(true);
    const back = vi.spyOn(window.history, "back").mockReturnValue();
    const onPress = vi.fn<(press: Press) => void>();
    const drawn = { page: made, path: "x.html", pictures: undefined, onPress };
    await act(async () => root.render(createElement(Frame, drawn)));
    const inside = { length: 3, 0: { length: 1 }, 1: { length: 1 } };
    Object.defineProperty(frame(), "contentWindow", { value: inside });
    await look();
    inside[1].length = 0;
    await look();
    expect(frame()?.style.pointerEvents).toBe("none");
    inside[1].length = 1;
    await look();
    expect(frame()?.style.pointerEvents).toBe("");
    expect(onPress.mock.calls).toEqual([[{ is: "decision", number: 2, shown: "2" }]]);
    expect(back).toHaveBeenCalledOnce();
    vi.restoreAllMocks();
  });

  describe("in a browser that empties a frame it blocks", () => {
    const CART_AT = `${window.location.origin}/notebook/tasks/b/cart.png`;
    const PAGE = page('<a href="b/cart.png">cart</a><a href="b/two.html">two</a>', "tasks/x.html");
    let holds = 1;
    let back: MockInstance<History["back"]>;
    beforeEach(() => {
      holds = 1;
      vi.stubGlobal("CSS", { supports: () => true, escape: String });
      back = vi.spyOn(window.history, "back").mockReturnValue();
      document.body.append(element);
    });
    afterEach(() => {
      vi.restoreAllMocks();
      element.remove();
    });
    /** Has the frame load what holds so many frames: 1 is our page, and none what the browser put there. */
    const load = (frames: number) => {
      holds = frames;
      const drawn = frame();
      Object.defineProperty(drawn, "contentWindow", {
        configurable: true,
        get: () => ({ length: holds }),
      });
      act(() => void drawn?.dispatchEvent(new Event("load")));
    };
    const drawPage = async (isTaken: boolean) => {
      const drawn = createElement(Frame, { page: PAGE, path: "x.html", pictures: undefined });
      await act(async () =>
        root.render(createElement(LinksTaken, { value: () => isTaken }, drawn)),
      );
      load(1);
      return frame();
    };
    /** A click on the link to `at`, which empties the frame; the step back leaves so many in it. */
    const click = async (at: string, then: number) => {
      const going = block(at);
      load(0);
      expect(frame()?.style.opacity).toBe("0");
      load(then);
      return going;
    };

    it("draws its page anew only where the browser emptied the frame as it blocked it", async () => {
      const before = await drawPage(false);
      expect(await block(TWO_AT)).toBe("/");
      expect(frame()).toBe(before);
      load(0);
      expect(back).toHaveBeenCalledOnce();
      load(1);
      expect(window.location.pathname).toBe("/notebook/tasks/b/two.html");
      expect(frame()?.getAttribute("srcdoc")).toBe(before?.getAttribute("srcdoc"));
      expect(frame()).not.toBe(before);
    });

    it("leaves its page as it is under a picture the browser brought it back for, else draws it at the link", async () => {
      const before = await drawPage(true);
      await click(CART_AT, 1);
      expect(frame()).toBe(before);
      expect(before?.style.opacity).toBe("");
      await click(CART_AT, 0);
      expect(frame()).not.toBe(before);
      expect(frame()?.getAttribute("srcdoc")).toContain("scroll-initial-target");
    });

    it("draws its page anew at a chart that was pressed, where the browser didn't bring it back", async () => {
      await act(async () =>
        root.render(
          createElement(Frame, { page: charted(true), path: "x.html", pictures: new Map() }),
        ),
      );
      await act(() => new Promise((done) => setTimeout(done, 50)));
      load(1);
      const before = frame();
      await click(CHART_AT, 1);
      expect([frame() === before, large()]).toEqual([true, 1]);
      act(() => window.history.replaceState(null, ""));
      await click(CHART_AT, 0);
      expect(frame()).not.toBe(before);
      expect(frame()?.getAttribute("srcdoc")).toContain("scroll-initial-target");
    });

    it("draws a page that asks anew once the chart it was emptied for is closed, and then only", async () => {
      const asked = [{ number: 1, question: "Go?", shown: "1", options: [] }];
      const drawnAnew = async (of: ReturnType<typeof charted>) => {
        await draw(of, new Map());
        load(1);
        await click(CHART_AT, 0);
        const under = frame();
        act(() => {
          window.history.replaceState(null, "");
          window.dispatchEvent(new PopStateEvent("popstate"));
        });
        return [large(), frame() !== under];
      };
      expect(await drawnAnew(charted(true, "pie", "word", asked))).toEqual([0, true]);
      expect(await drawnAnew(charted(true))).toEqual([0, false]);
    });

    it("stands at the chart that was pressed when its page is named anew after that", async () => {
      await draw(charted(true), new Map());
      load(1);
      await click(CHART_AT, 0);
      await draw(charted(true, "pie", "other"), new Map());
      const html = frame()?.getAttribute("srcdoc");
      const startsAt = CSS.escape(CHART_AT.replace("word", "other"));
      expect(html).toContain(`[href="${startsAt}"]::before`);
    });

    it("goes on from a click though it is drawn again meanwhile", async () => {
      await drawPage(true);
      await block(CART_AT);
      const took = vi.fn<() => boolean>(() => true);
      const drawn = createElement(Frame, { page: PAGE, path: "x.html", pictures: undefined });
      await act(async () => root.render(createElement(LinksTaken, { value: took }, drawn)));
      load(0);
      load(1);
      expect(took).toHaveBeenCalledOnce();
    });

    it("draws its page anew where the browser emptied the frame for no click", async () => {
      const before = await drawPage(true);
      load(0);
      await act(() => new Promise((done) => setTimeout(done, 150)));
      expect(frame()).not.toBe(before);
    });

    it("opens nothing more for a click that came through as a picture opened", async () => {
      const took = vi.fn<() => boolean>(() => true);
      const drawn = createElement(Frame, { page: PAGE, path: "x.html", pictures: undefined });
      await act(async () => root.render(createElement(LinksTaken, { value: took }, drawn)));
      load(1);
      window.history.replaceState({ over: "tasks/b/cart.png" }, "");
      await click(CART_AT, 1);
      expect(took).not.toHaveBeenCalled();
    });
  });

  it("tells which of the app's marks was pressed, and goes nowhere", async () => {
    const made = asking();
    const onPress = vi.fn<(press: Press) => void>();
    const drawn = { page: made, path: "x.html", pictures: undefined, onPress };
    await act(async () => root.render(createElement(Frame, drawn)));
    const [, second = ""] = [...made.marks.presses.keys()];
    expect(made.html).toContain(`href="${second}"`);
    expect(await block(second)).toBe("/");
    expect(onPress.mock.calls).toEqual([[{ is: "decision", number: 2, shown: "2" }]]);
  });

  it("leaves a link to who takes the links around it", async () => {
    const took: unknown[] = [];
    const take = (to: unknown) => took.push(to) > 0;
    const drawn = createElement(Frame, { page: LINKED, path: "x.html", pictures: undefined });
    await act(async () => root.render(createElement(LinksTaken, { value: take }, drawn)));
    expect(await block(TWO_AT)).toBe("/");
    expect(took).toEqual([{ name: "notebook-file", path: "tasks/b/two.html" }]);
  });
});
