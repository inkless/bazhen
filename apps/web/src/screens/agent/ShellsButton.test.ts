// @vitest-environment happy-dom
import { act } from "react";
import { afterEach, describe, expect, it } from "vitest";
import { clear, draw } from "./page.fixture.ts";
import { ShellsButton } from "./ShellsButton.tsx";

afterEach(clear);

describe("ShellsButton", () => {
  it.each([true, false])(
    "counts the shells, says it shows them (%s), and asks to toggle",
    (shown) => {
      let toggles = 0;
      const { box } = draw(ShellsButton, { count: 3, shown, onToggle: () => (toggles += 1) });
      const button = box.querySelector("button");
      act(() => button?.click());
      expect([button?.textContent, button?.getAttribute("aria-pressed"), toggles]).toEqual([
        "Shells 3",
        String(shown),
        1,
      ]);
    },
  );
});
