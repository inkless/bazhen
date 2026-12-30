// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { currentOver, closeOver, isAnyOver } from "../../../shell/router.tsx";
import { Chart } from "./Chart.tsx";
import { ChartsContext, MeansContext, type Seen, useAllDrawn, useCharts } from "./charts.ts";
import { type Does, drawing, meansOf } from "./charts.fixture.ts";
import type { Means } from "./closed.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

/** The room every element has, and what tells of a change to it. */
let room = 700;
const watching = new Set<() => void>();
const onResize = () => {
  for (const told of watching) told();
};
const urls = { made: 0, freed: 0 };
let unmount = () => {};

beforeEach(() => {
  room = 700;
  Object.assign(urls, { made: 0, freed: 0 });
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  vi.spyOn(HTMLElement.prototype, "clientWidth", "get").mockImplementation(() => room);
  vi.spyOn(URL, "createObjectURL").mockImplementation(() => `blob:${(urls.made += 1)}`);
  vi.spyOn(URL, "revokeObjectURL").mockImplementation(() => void (urls.freed += 1));
  vi.stubGlobal(
    "ResizeObserver",
    class {
      readonly told: () => void;
      constructor(told: () => void) {
        this.told = told;
      }
      observe() {
        watching.add(this.told);
      }
      disconnect() {
        watching.delete(this.told);
      }
    },
  );
});
afterEach(() => {
  unmount();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  vi.useRealTimers();
});

const settle = () =>
  act(async () => {
    await vi.dynamicImportSettled();
    await vi.advanceTimersByTimeAsync(400);
  });

/** The charts of one page, each of `texts` one, drawn as `does` says. */
async function drawn(texts: readonly string[], does: Does = drawing) {
  const { means, seen } = meansOf(does);
  const element = document.body.appendChild(document.createElement("div"));
  const root = createRoot(element);
  const said = { areDrawn: [] as boolean[] };
  const Page = ({ of }: { of: readonly string[] }) => {
    const { charts, areDrawn } = useCharts(of);
    said.areDrawn.push(areDrawn);
    return createElement(
      ChartsContext,
      { value: charts },
      of.map((text, i) => createElement(Chart, { key: i, text, number: i + 1 })),
    );
  };
  const show = async (of: readonly string[]) => {
    act(() =>
      root.render(createElement(MeansContext, { value: means }, createElement(Page, { of }))),
    );
    await settle();
  };
  unmount = () => {
    act(() => root.unmount());
    element.remove();
  };
  await show(texts);
  const pictures = () =>
    [...element.querySelectorAll("img")].map((img) => [img.getAttribute("src"), img.width]);
  return { element, seen, said, show, pictures };
}

/** Presses the first of the page's charts. */
function press() {
  const chart = document.querySelector<HTMLElement>('[aria-label^="Show it large: Flowchart"]');
  act(() => chart?.click());
}

const large = () => [...document.querySelectorAll('[role="dialog"]')];

/** One that is drawn the first time it is asked for, and is too large from then on. */
function drawnOnce(): Does {
  let count = 0;
  return (ask) => {
    count += 1;
    return count === 1 ? drawing(ask) : { is: "too-large", id: ask.id };
  };
}

describe("a chart", () => {
  it("is a picture that says what it is, with its text a press away", async () => {
    const { element } = await drawn(["flowchart LR\n A --> B"]);
    expect(element.querySelector("img")?.alt).toBe("Flowchart: Start, Done");
    expect(element.querySelector("details")?.open).toBe(false);
    expect(element.querySelector("details pre")?.textContent).toBe("flowchart LR\n A --> B");
  });

  it("is asked for the room it has, and again only once it is shown too small there", async () => {
    const { seen, pictures } = await drawn(["a"]);
    const rooms = () => seen.asked.map((ask) => ask.room);
    expect([rooms(), pictures()]).toEqual([[700], [["blob:1", 1_024]]]);
    room = 610;
    onResize();
    await settle();
    expect(rooms()).toEqual([700]);
    room = 380;
    onResize();
    await settle();
    expect([rooms(), pictures()]).toEqual([[700, 380], [["blob:2", 324]]]);
    room = 390;
    onResize();
    await settle();
    expect(rooms()).toEqual([700, 380]);
    room = 900;
    onResize();
    await settle();
    expect([rooms(), pictures(), urls.freed]).toEqual([[700, 380, 900], [["blob:3", 1_024]], 2]);
  });

  it("isn't asked for while it is out of sight", async () => {
    room = 0;
    const { seen, element } = await drawn(["a"]);
    expect(seen.asked).toEqual([]);
    room = 700;
    onResize();
    await settle();
    expect([seen.asked.length, element.querySelectorAll("img").length]).toEqual([1, 1]);
  });

  it("stays as it is where it can't be drawn for another room", async () => {
    const { seen, pictures } = await drawn(["a"], drawnOnce());
    room = 380;
    onResize();
    await settle();
    expect([seen.asked.length, pictures()]).toEqual([2, [["blob:1", 1_024]]]);
  });

  it("shows its text, why, and the line of its mistake", async () => {
    const { element } = await drawn(["flowchart LR\n A --> [\n B"], ({ id }) => ({
      is: "mistake",
      id,
      message: "Expected a <node>",
      line: 2,
    }));
    expect(element.querySelector("p")?.textContent).toBe(
      "The chart has a mistake in line 2: Expected a <node>",
    );
    expect(element.querySelector("mark")?.textContent).toBe(" A --> [\n");
    expect(element.querySelector("pre")?.textContent).toBe("flowchart LR\n A --> [\n B");
    expect(element.querySelector("img, details")).toBeNull();
  });

  it.each([
    ["too-large", { is: "too-large" }, "The chart is too large to draw, so this is its text."],
    ["failed", { is: "odd" }, "The chart couldn't be drawn, so this is its text."],
    [
      "wrong in no line",
      { is: "mistake", message: "No", line: null },
      "The chart has a mistake: No",
    ],
  ])("says why it is only its text: %s", async (_, answer, why) => {
    const { element } = await drawn(["a"], ({ id }) => ({ ...answer, id }));
    expect([
      element.querySelector("p")?.textContent,
      element.querySelector("pre")?.textContent,
    ]).toEqual([why, "a"]);
  });

  it("is its text alone where nothing draws charts", () => {
    const element = document.createElement("div");
    const root = createRoot(element);
    act(() => root.render(createElement(Chart, { text: "a", number: 1 })));
    expect(element.innerHTML).toBe('<pre class="md-block">a</pre>');
    act(() => root.unmount());
  });
});

describe("a page's charts", () => {
  it("are told the colours of both schemes, which are not the same", async () => {
    const { seen } = await drawn(["a"]);
    expect(seen.asked.map(({ light }) => light["darkMode"])).toEqual([false]);
    expect(seen.asked.map(({ dark }) => dark["darkMode"])).toEqual([true]);
    const grounds = seen.asked.flatMap(({ light, dark }) =>
      [light, dark].map((look) => look["background"]),
    );
    expect(new Set(grounds).size).toBe(2);
  });

  it("are drawn in its order in one place, which goes with the page, and their pictures too", async () => {
    const { seen, said } = await drawn(["a", "b", "c"]);
    expect([seen.asked.map(({ text }) => text), seen.opened]).toEqual([["a", "b", "c"], 1]);
    expect([said.areDrawn[0], said.areDrawn.at(-1)]).toEqual([false, true]);
    expect([urls.made, urls.freed, seen.closed]).toEqual([3, 0, 0]);
    unmount();
    unmount = () => {};
    expect([urls.freed, seen.closed]).toEqual([3, 1]);
  });

  it("are drawn while less than 3 MB of them are held, and none is begun after that", async () => {
    const size = vi.spyOn(Blob.prototype, "size", "get");
    for (const bytes of [1_400_000, 1_700_000, 10]) size.mockReturnValueOnce(bytes);
    const { element, pictures, seen } = await drawn(["a", "b", "c"]);
    expect([pictures().length, urls.made, seen.asked.length]).toEqual([1, 1, 2]);
    const why = "The page has more charts than are drawn, so this is its text.";
    expect([...element.querySelectorAll("p")].map((p) => p.textContent)).toEqual([why, why]);
  });

  it("are held one at a time each, so that one drawn for another room has the share of the last", async () => {
    vi.spyOn(Blob.prototype, "size", "get").mockReturnValue(1_600_000);
    const { pictures } = await drawn(["a", "b"]);
    const widths = [pictures().map(([, width]) => width)];
    for (const width of [380, 900, 380]) {
      room = width;
      onResize();
      await settle();
      widths.push(pictures().map(([, wide]) => wide));
    }
    expect([widths, urls]).toEqual([[[1_024], [324], [1_024], [324]], { made: 4, freed: 3 }]);
  });

  it("have a place anew for each page, and show no chart of the one before", async () => {
    const { seen, show, element, pictures } = await drawn(["a"]);
    await show(["b"]);
    expect([seen.opened, seen.closed, pictures()]).toEqual([2, 1, [["blob:2", 1_024]]]);
    expect(element.querySelector("details pre")?.textContent).toBe("b");
  });
});

it("a chart written anew shows nothing of what it was while it is drawn", async () => {
  const { show, element, pictures } = await drawn(["a"]);
  room = 0;
  await show(["b"]);
  expect([element.querySelectorAll(".chart").length, pictures()]).toEqual([1, []]);
});

describe("a chart pressed", () => {
  it("is large over the page until a step back, which leaves the page as it was", async () => {
    await drawn(["a", "b"]);
    const steps = window.history.length;
    press();
    await settle();
    expect(large().map((one) => one.getAttribute("aria-label"))).toEqual(["Flowchart"]);
    expect(large()[0]?.querySelector("img")?.getAttribute("src")).toBe("blob:1");
    expect([window.history.length, isAnyOver(), currentOver()]).toEqual([
      steps + 1,
      true,
      undefined,
    ]);
    const back = new Promise((done) => window.addEventListener("popstate", done, { once: true }));
    closeOver();
    await back;
    await settle();
    expect([large(), isAnyOver()]).toEqual([[], false]);
  });
});

/** What the hook gives for `texts`, at each drawing of a page that has them. */
async function seenOf(texts: readonly string[], does: Does = drawing) {
  const { means, seen } = meansOf(does);
  const root = createRoot(document.createElement("div"));
  const given: (readonly Seen[] | undefined)[] = [];
  const Page = ({ of }: { of: readonly string[] }) => {
    given.push(useAllDrawn(of, () => room));
    return null;
  };
  const show = async (of: readonly string[]) => {
    const page = createElement(Page, { of });
    act(() => root.render(createElement(MeansContext, { value: means }, page)));
    await settle();
    return given.at(-1)?.map(({ is }) => is);
  };
  unmount = () => act(() => root.unmount());
  return { first: await show(texts), given, show, seen };
}

/** A web page with the charts `of`. */
function AllDrawn({ of }: { of: readonly string[] }) {
  useAllDrawn(of, () => room);
  return null;
}

/** Means that begin a chart and never end with it. */
function unanswered() {
  const { means, seen } = meansOf(() => null);
  const open: Means["open"] = (heard) => means.open((said) => said !== null && heard(said));
  return { means: { ...means, open }, seen };
}

const after: Means["after"] = (ms, go) => {
  const timer = setTimeout(go, ms);
  return () => clearTimeout(timer);
};

/** Does `run` as in a browser: `act` leaves no time between an effect of the layout and an ordinary one. */
async function asInABrowser(run: () => Promise<void>) {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: false });
  await run().finally(() => Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true }));
}

/** Lets the app do all it has begun. */
async function turns() {
  for (let i = 0; i < 20; i += 1) await new Promise((done) => requestAnimationFrame(done));
}

describe("the charts of a web page", () => {
  it("are seen all at once, and drawn once while they say the same, in another width too", async () => {
    const { first, given, show, seen } = await seenOf(["a", "b"]);
    expect([given[0], first]).toEqual([undefined, ["drawn", "drawn"]]);
    room = 300;
    onResize();
    expect(await show(["a", "b"])).toEqual(["drawn", "drawn"]);
    expect([seen.asked.length, urls]).toEqual([2, { made: 2, freed: 0 }]);
    const before = given.length;
    expect(await show(["c"])).toEqual(["drawn"]);
    // Never those of the texts before.
    expect(given[before]).toBeUndefined();
    expect([seen.asked.length, urls]).toEqual([3, { made: 3, freed: 2 }]);
    unmount();
    expect(urls.freed).toBe(3);
  });

  it("leave no place open where the page changes while they are drawn", async () => {
    const { means, seen } = unanswered();
    const root = createRoot(document.createElement("div"));
    const show = (of: readonly string[]) =>
      root.render(createElement(MeansContext, { value: means }, createElement(AllDrawn, { of })));
    await asInABrowser(async () => {
      show(["a", "b"]);
      await vi.waitFor(() => expect(seen.asked).not.toEqual([]), { interval: 0 });
      show(["e"]);
      await turns();
      root.unmount();
      await turns();
    });
    expect(seen.closed).toBe(seen.opened);
  });

  it.each([0, 5_000])(
    "open no place where the page is gone before the library came, after %i ms",
    async (ms) => {
      const { means: all, seen } = meansOf();
      const waits: ((library: string) => void)[] = [];
      const library = () => new Promise<string>((done) => void waits.push(done));
      const root = createRoot(document.createElement("div"));
      const page = createElement(AllDrawn, { of: ["a"] });
      await act(async () => {
        root.render(createElement(MeansContext, { value: { ...all, after, library } }, page));
      });
      await act(async () => vi.advanceTimersByTime(ms));
      act(() => root.unmount());
      await act(async () => waits[0]?.("library"));
      // Nor is it fetched again, for a chart that nobody waits for.
      expect([waits.length, seen.opened]).toEqual([1, 0]);
    },
  );

  it("are none in a page without any, at once and with nothing opened", async () => {
    const { given, seen } = await seenOf([]);
    expect([given[0], seen.opened]).toEqual([[], 0]);
  });

  it("are drawn while the page holds less than 3 MB of them, and the rest are their text", async () => {
    vi.spyOn(Blob.prototype, "size", "get").mockReturnValue(1_400_000);
    const { first, show } = await seenOf(["a", "b", "c"]);
    expect([first, urls]).toEqual([["drawn", "drawn", "too-many"], { made: 2, freed: 0 }]);
    // Another page has its own share.
    expect(await show(["d", "e"])).toEqual(["drawn", "drawn"]);
    expect(urls).toEqual({ made: 4, freed: 2 });
  });
});
