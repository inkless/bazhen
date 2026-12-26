// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import { Switch, type SwitchProps } from "./Switch.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];

afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
  document.body.replaceChildren();
});

/** A switch for `over`, and what it was turned to since. */
function drawn(over: Partial<SwitchProps> = {}) {
  const turned: boolean[] = [];
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  roots.push(root);
  act(() =>
    root.render(
      createElement(Switch, {
        label: "Git worktree",
        isSelected: false,
        onChange: (isSelected) => turned.push(isSelected),
        ...over,
      }),
    ),
  );
  return turned;
}

const control = () => document.querySelector<HTMLInputElement>("[role=switch]");
const wordsOf = (attribute: string) =>
  document.getElementById(control()?.getAttribute(attribute) ?? "")?.textContent;
const press = (selector: string) =>
  act(() => document.querySelector<HTMLElement>(selector)?.click());

describe("Switch", () => {
  it("is named by its label alone, and described by its help", () => {
    drawn({ help: "A copy of the code for each task." });
    expect([wordsOf("aria-labelledby"), wordsOf("aria-describedby")]).toEqual([
      "Git worktree",
      "A copy of the code for each task.",
    ]);
  });

  it("is turned by a press on its words as on its track, to what it isn't", () => {
    const turned = drawn();
    press(".switch-label");
    press(".switch-track");
    expect(turned).toEqual([true, true]);
  });

  it("stays as it is told it is, whatever it was turned to", () => {
    drawn({ isSelected: true });
    press(".switch-track");
    expect(control()?.checked).toBe(true);
  });

  it("isn't turned while it is disabled", () => {
    const turned = drawn({ isDisabled: true });
    press(".switch-track");
    expect(turned).toEqual([]);
  });
});
