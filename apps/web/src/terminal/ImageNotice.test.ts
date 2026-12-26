// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { ImageNotice } from "./ImageNotice.tsx";
import type { PastedImage } from "./image-paste.ts";

let root: Root | undefined;

beforeEach(() => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  vi.useFakeTimers();
});

afterEach(() => {
  act(() => root?.unmount());
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

/** What the notice of `image` says at once, and in a second. */
function said(image: PastedImage) {
  const parent = document.createElement("div");
  root = createRoot(parent);
  act(() => root?.render(createElement(ImageNotice, { image })));
  const atOnce = parent.textContent;
  act(() => {
    vi.advanceTimersByTime(1000);
  });
  return [atOnce, parent.textContent];
}

it("says an image is on its way only once that is slow", () => {
  expect(said("uploading")).toEqual(["", "Pasting the image…"]);
});

it("says at once why an image wasn't pasted", () => {
  const words = "Image not pasted: it is larger than 32 MB.";
  expect(said({ why: "too large" })).toEqual([words, words]);
});
