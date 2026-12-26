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
    const { box } = draw(ChangesButton, { data, shown: "hidden", onToggle: () => undefined });
    expect(box.querySelector("button")?.textContent).toBe(label);
  });

  it.each([
    ["hidden", "false"],
    ["half", "true"],
    ["full", "true"],
    ["cramped", "true"],
  ] as const)("says whether they show while they are %s, and asks to toggle", (shown, pressed) => {
    let toggles = 0;
    const { box } = draw(ChangesButton, { data: null, shown, onToggle: () => (toggles += 1) });
    const button = box.querySelector("button");
    act(() => button?.click());
    expect([button?.getAttribute("aria-pressed"), toggles]).toEqual([pressed, 1]);
  });
});
