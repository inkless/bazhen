import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, describe, expect, it, vi } from "vitest";
import { Button, type ButtonProps, IconButton } from "./Button.tsx";
import { Icon } from "./Icon.tsx";
import type { IconName } from "./icons.generated.tsx";

const draw = (icon: IconName, label: string) =>
  renderToStaticMarkup(createElement(IconButton, { icon, "aria-label": label }));

const plus = renderToStaticMarkup(createElement(Icon, { name: "plus", size: "sm" }));
const button = (isPending: boolean) => {
  const props: ButtonProps = { icon: "plus", isPending, children: "Agent" };
  return renderToStaticMarkup(createElement(Button, props));
};
const spinner = 'role="progressbar" aria-label="busy"';

afterEach(() => {
  vi.restoreAllMocks();
});

describe("IconButton", () => {
  it("is named by its label alone", () => {
    const error = vi.spyOn(console, "error").mockImplementation(() => undefined);
    expect(draw("x", "Close")).toContain('aria-label="Close"');
    expect(error).not.toHaveBeenCalled();
  });

  // Each row takes an icon of its own, as a blank label is reported once for each icon.
  it.each([
    ["", "check"],
    [" ", "chevron-down"],
    ["\t\n", "chevron-up"],
  ] as const)(
    "names one with a blank label (%j) by its icon, %s, and reports it once",
    (label, icon) => {
      const error = vi.spyOn(console, "error").mockImplementation(() => undefined);
      expect(draw(icon, label)).toContain(`aria-label="${icon}"`);
      expect(draw(icon, label)).toContain(`aria-label="${icon}"`);
      expect(error).toHaveBeenCalledOnce();
      expect(error.mock.calls[0]?.[0]).toContain("blank label");
    },
  );
});

describe("Button", () => {
  it("draws a spinner named busy in its icon's place only while busy", () => {
    expect(button(true)).toContain(spinner);
    expect(button(true)).not.toContain(plus);
    expect(button(false)).toContain(plus);
    expect(button(false)).not.toContain(spinner);
  });

  // The name is read from the content in order, so the label comes first: "Agent busy".
  it("keeps its label while busy, before the spinner", () => {
    const markup = button(true);
    expect(markup.indexOf(">Agent<")).toBeGreaterThan(-1);
    expect(markup.indexOf(">Agent<")).toBeLessThan(markup.indexOf(spinner));
  });
});
