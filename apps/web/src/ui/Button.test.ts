import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, describe, expect, it, vi } from "vitest";
import { IconButton } from "./Button.tsx";
import type { IconName } from "./icons.generated.tsx";

const draw = (icon: IconName, label: string) =>
  renderToStaticMarkup(createElement(IconButton, { icon, "aria-label": label }));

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
