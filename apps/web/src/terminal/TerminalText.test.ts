// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import type { BufferText } from "./buffer-text.ts";
import type { Copy } from "./clipboard-write.ts";
import { CopyContext } from "./streams.ts";
import { TerminalText } from "./TerminalText.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

let root: Root | undefined;
afterEach(() => act(async () => root?.unmount()));

/** Opens the sheet on `over` a two-line text, with `copy` for the page's clipboard. */
async function opened(copy: Copy | null, over: Partial<BufferText> = {}) {
  const taken = { text: "one\ntwo", fullScreen: false, isCut: false, ...over };
  const sheet = createElement(TerminalText, { taken, isOpen: true, onOpenChange: () => {} });
  root = createRoot(document.body.appendChild(document.createElement("div")));
  await act(async () => root?.render(createElement(CopyContext, { value: copy }, sheet)));
}

const foot = () => document.querySelector(".terminal-text-foot");
const copyAll = () => foot()?.querySelector("button");
const words = () => foot()?.querySelector("p:not([aria-live])")?.textContent;

describe("the sheet with a terminal's text", () => {
  it("copies all of the text while the tap is handled, and says so once it is copied", async () => {
    const copied: unknown[] = [];
    await opened((text) => {
      copied.push(text);
      return Promise.resolve();
    });
    expect(copyAll()?.textContent).toBe("Copy all");
    await act(async () => {
      copyAll()?.click();
      expect(copied).toEqual(["one\ntwo"]);
    });
    expect(copyAll()?.textContent).toBe("Copied");
  });

  it("says a refused copy didn't happen, and offers it again", async () => {
    await opened(() => Promise.reject(new Error("denied")));
    await act(async () => copyAll()?.click());
    expect([foot()?.querySelector('[role="alert"]')?.textContent, copyAll()?.textContent]).toEqual([
      "It wasn't copied. Select the text and copy it from there.",
      "Copy all",
    ]);
  });

  it("has the text alone where the page has no clipboard", async () => {
    await opened(null);
    expect([document.querySelector("pre")?.textContent, foot()]).toEqual(["one\ntwo", null]);
  });

  it("offers no copy of a terminal with no text, and says it has none", async () => {
    await opened(() => Promise.resolve(), { text: "" });
    expect([words(), copyAll()]).toEqual(["This terminal has no text yet.", null]);
  });
});
