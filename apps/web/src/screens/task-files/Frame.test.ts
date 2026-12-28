// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { LinksTaken } from "../../shell/router.tsx";
import { fileRoute } from "./folder.ts";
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

  it("draws its page anew only where the browser emptied the frame as it blocked it", async () => {
    await draw(LINKED, new Map());
    const before = frame();
    const load = () => act(() => void before?.dispatchEvent(new Event("load")));
    load();
    await block(TWO_AT);
    expect(frame()).toBe(before);
    load();
    window.history.pushState(null, "", window.location.pathname);
    load();
    const going = block(TWO_AT);
    load();
    await going;
    expect(frame()?.getAttribute("srcdoc")).toBe(before?.getAttribute("srcdoc"));
    expect(frame()).not.toBe(before);
  });

  it("leaves its page as it is under a picture the browser brought it back for, else draws it at the link", async () => {
    const at = `${window.location.origin}/notebook/tasks/b/cart.png`;
    const made = page('<a href="b/cart.png">cart</a>', "tasks/x.html");
    const drawn = createElement(Frame, { page: made, path: "x.html", pictures: undefined });
    document.body.append(element);
    await act(async () => root.render(createElement(LinksTaken, { value: () => true }, drawn)));
    const before = frame();
    let frames = 1;
    Object.defineProperty(before, "contentWindow", {
      get: () => ({ length: frames }),
    });
    const load = () => act(() => void before?.dispatchEvent(new Event("load")));
    /** A click the browser empties the frame for, and brings back as `then` many frames. */
    const emptied = async (then: number) => {
      load();
      window.history.pushState(null, "", window.location.pathname);
      load();
      frames = then;
      const going = block(at);
      load();
      await going;
    };
    await emptied(1);
    expect(frame()).toBe(before);
    await emptied(0);
    expect(frame()).not.toBe(before);
    expect(frame()?.getAttribute("srcdoc")).toContain("scroll-initial-target");
    element.remove();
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
