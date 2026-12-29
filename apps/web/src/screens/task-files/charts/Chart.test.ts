// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { currentOver, closeOver, isAnyOver } from "../../../shell/router.tsx";
import { Chart } from "./Chart.tsx";
import { ChartsContext, MeansContext, useCharts } from "./charts.ts";
import { type Does, drawing, meansOf } from "./charts.fixture.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

/** The room every element has, and what tells of a change to it. */
let room = 700;
let onResize = () => {};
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
      constructor(told: () => void) {
        onResize = told;
      }
      observe() {}
      disconnect() {}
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
