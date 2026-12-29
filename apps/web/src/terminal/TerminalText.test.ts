// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { BufferText } from "./buffer-text.ts";
import type { Copy } from "./clipboard-write.ts";
import { CopyContext } from "./streams.ts";
import { TerminalText } from "./TerminalText.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

let root: Root | undefined;
afterEach(async () => {
  vi.restoreAllMocks();
  await act(async () => root?.unmount());
  getSelection()?.removeAllRanges();
});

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

/** Tells the sheet's dialog of focus, as a browser does where nothing else had it or gets it. */
const tellFocus = (type: "focusin" | "focusout") =>
  document.querySelector("[role=dialog]")?.dispatchEvent(new FocusEvent(type, { bubbles: true }));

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

  it("opens with the word that was pressed selected, and nothing where a blank line was or nothing was pressed", async () => {
    const selected: (string | undefined)[] = [];
    for (const over of [
      { text: "one two\nthree", pressed: { start: 4, end: 7 } },
      { text: "one\n\ntwo", pressed: { start: 4, end: 4 } },
      {},
    ]) {
      await opened(null, over);
      selected.push(getSelection()?.toString());
      await act(async () => root?.unmount());
      getSelection()?.removeAllRanges();
    }
    expect(selected).toEqual(["two", "", ""]);
  });

  it("selects again what Safari drops as its dialog loses focus for a moment, and not what was cleared", async () => {
    await opened(null, { text: "one two", pressed: { start: 4, end: 7 } });
    document.dispatchEvent(new Event("selectionchange"));
    tellFocus("focusout");
    getSelection()?.removeAllRanges();
    document.dispatchEvent(new Event("selectionchange"));
    tellFocus("focusin");
    const again = getSelection()?.toString();
    getSelection()?.removeAllRanges();
    document.dispatchEvent(new Event("selectionchange"));
    for (const type of ["focusin", "focusout", "focusin"] as const) tellFocus(type);
    expect([again, getSelection()?.toString()]).toEqual(["two", ""]);
  });

  it("copies what is selected and says so, and all of the text once nothing is", async () => {
    const copied: unknown[] = [];
    const copy: Copy = (text) => {
      copied.push(text);
      return Promise.resolve();
    };
    await opened(copy, { text: "one two", pressed: { start: 4, end: 7 } });
    const said = [copyAll()?.textContent];
    await act(async () => copyAll()?.click());
    said.push(copyAll()?.textContent);
    await act(async () => {
      vi.spyOn(performance, "now").mockReturnValue(Number.MAX_SAFE_INTEGER);
      getSelection()?.removeAllRanges();
      document.dispatchEvent(new Event("selectionchange"));
    });
    said.push(copyAll()?.textContent);
    await act(async () => copyAll()?.click());
    expect(said).toEqual(["Copy selected", "Copied", "Copy all"]);
    expect(copied).toEqual(["two", "one two"]);
  });

  it("copies what was selected though the tap on its button clears that first", async () => {
    const copied: unknown[] = [];
    const copy: Copy = (text) => {
      copied.push(text);
      return Promise.resolve();
    };
    await opened(copy, { text: "one two", pressed: { start: 4, end: 7 } });
    const pointer = { bubbles: true, button: 0, pointerId: 1, pointerType: "touch" };
    await act(async () => {
      copyAll()?.dispatchEvent(new PointerEvent("pointerdown", pointer));
      getSelection()?.removeAllRanges();
      document.dispatchEvent(new Event("selectionchange"));
    });
    const pressed = [copyAll()?.textContent, getSelection()?.toString()];
    await act(async () => {
      copyAll()?.dispatchEvent(new PointerEvent("pointerup", pointer));
      copyAll()?.click();
    });
    expect([pressed, copied]).toEqual([["Copy selected", "two"], ["two"]]);
  });
});
