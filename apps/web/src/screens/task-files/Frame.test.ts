// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { Frame } from "./Frame.tsx";
import { type InPage, type InPages, marked } from "./pictures.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

let root: Root;
let element: HTMLElement;
beforeEach(() => {
  element = document.createElement("div");
  root = createRoot(element);
});
afterEach(() => {
  act(() => root.unmount());
  vi.unstubAllGlobals();
});

const page = (text: string) => {
  const made = marked(text, "x.html", (path) => path.endsWith(".png"));
  if (made === undefined) throw new Error("it isn't drawn");
  return made;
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
    expect([element.textContent, frame()?.getAttribute("sandbox")]).toEqual(["", ""]);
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
});
