// @vitest-environment happy-dom
import { act } from "react";
import { afterEach, describe, expect, it } from "vitest";
import { clear, draw } from "../page.fixture.ts";
import { ChangesButton } from "./ChangesButton.tsx";
import { LARK, LARK_WEB, changesOf } from "./changes.fixture.ts";

afterEach(clear);

describe("ChangesButton", () => {
  it.each([
    [null, "Changes"],
    [changesOf(), "Changes"],
    [changesOf(LARK, LARK_WEB), "Changes 4"],
  ])("counts the files of every repository once they are read, and none as none", (data, label) => {
    const { box } = draw(ChangesButton, { data, isShown: false, onToggle: () => undefined });
    expect(box.querySelector("button")?.textContent).toBe(label);
  });

  it.each([
    ["hidden", false],
    ["shown", true],
  ])("says whether they show while they are %s, and asks to toggle", (_, isShown) => {
    let toggles = 0;
    const { box } = draw(ChangesButton, { data: null, isShown, onToggle: () => (toggles += 1) });
    const button = box.querySelector("button");
    act(() => button?.click());
    expect([button?.getAttribute("aria-pressed"), toggles]).toEqual([String(isShown), 1]);
  });
});
