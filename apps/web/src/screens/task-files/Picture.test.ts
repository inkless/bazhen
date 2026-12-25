// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { Picture } from "./Picture.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

/** Each image asked for, in order, and what the browser would tell of it. */
let asked: HTMLImageElement[] = [];
let isReduced = false;
const motion = new EventTarget();
let root: Root;
let element: HTMLElement;

beforeEach(() => {
  asked = [];
  isReduced = false;
  vi.stubGlobal("Image", function Asked() {
    const image = document.createElement("img");
    asked.push(image);
    return image;
  });
  vi.stubGlobal("matchMedia", (query: string) =>
    Object.assign(motion, {
      get matches() {
        return isReduced && query === "(prefers-reduced-motion: reduce)";
      },
    }),
  );
  element = document.createElement("div");
  root = createRoot(element);
});
afterEach(() => {
  act(() => root.unmount());
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

const draw = (blob: Blob) =>
  act(() => root.render(createElement(Picture, { blob, name: "a.png" })));
const gif = () => new Blob(["GIF89a"], { type: "image/gif" });

/** Tells the image asked for `at` that it is read, `width` by `height` pixels. */
const load = (width: number, height: number, at = asked.length - 1) => {
  const image = asked[at];
  if (image === undefined) throw new Error("no image was asked for");
  Object.defineProperties(image, {
    naturalWidth: { value: width },
    naturalHeight: { value: height },
  });
  act(() => void image.dispatchEvent(new Event("load")));
};
const shown = () => element.querySelector("img");

describe("Picture", () => {
  it("shows a picture once it is read, by its file's name, with its size", () => {
    draw(gif());
    expect(element.childElementCount).toBe(0);
    load(720, 400);
    expect([shown()?.alt, shown()?.src]).toEqual(["a.png", asked[0]?.src]);
    expect(element.textContent).toBe("720 × 400 pixels");
  });

  it("puts none on the page that can't be read, or has too many pixels to draw", () => {
    draw(gif());
    act(() => void asked[0]?.dispatchEvent(new Event("error")));
    expect(element.textContent).toBe("This picture is damaged, so it can't be shown.");
    load(10_000, 5_001);
    expect([element.textContent, shown()]).toEqual([
      "It is too large to show here: 50 million pixels is the most for a picture.",
      null,
    ]);
    draw(gif());
    load(10_000, 5_000);
    expect(shown()).not.toBeNull();
  });

  it("stands at the first frame while less motion is asked for, and moves once it isn't", () => {
    const drawImage = vi.fn<(image: unknown, ...at: number[]) => void>();
    vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(
      Object.assign(Object.create(null), { drawImage }),
    );
    isReduced = true;
    draw(gif());
    load(30, 20);
    const still = element.querySelector("canvas");
    expect([still?.getAttribute("aria-label"), still?.width, still?.height, shown()]).toEqual([
      "a.png",
      30,
      20,
      null,
    ]);
    expect(drawImage.mock.calls).toEqual([[asked[0], 0, 0, 30, 20]]);
    isReduced = false;
    act(() => void motion.dispatchEvent(new Event("change")));
    expect([element.querySelector("canvas"), shown()?.alt]).toEqual([null, "a.png"]);
  });

  it("stands still in no more pixels than an iPhone's canvas may have, and a photo needs none", () => {
    isReduced = true;
    draw(gif());
    load(8192, 4096);
    const still = element.querySelector("canvas");
    expect([still?.width, still?.height]).toEqual([5792, 2896]);
    expect(element.textContent).toBe("8192 × 4096 pixels");
    draw(new Blob(["\xff"], { type: "image/jpeg" }));
    load(8000, 6000);
    expect([element.querySelector("canvas"), shown()?.alt]).toEqual([null, "a.png"]);
  });

  it("asks no more for one that is gone before it is read", () => {
    draw(gif());
    const [image] = asked;
    expect(image?.src).toMatch(/^blob:/);
    Object.defineProperty(image, "complete", { value: false });
    act(() => root.render(null));
    expect(image?.hasAttribute("src")).toBe(false);
  });

  it("stays until one written since is read, then gives way to it, and keeps neither after", () => {
    const freed = vi.spyOn(URL, "revokeObjectURL");
    draw(gif());
    load(1, 1);
    const [first] = asked;
    draw(gif());
    expect(shown()?.src).toBe(first?.src);
    act(() => void first?.dispatchEvent(new Event("error")));
    expect(shown()?.src).toBe(first?.src);
    load(2, 2);
    expect(shown()?.src).toBe(asked[1]?.src);
    act(() => root.render(null));
    expect(freed.mock.calls.flat()).toEqual(asked.map(({ src }) => src));
  });
});
