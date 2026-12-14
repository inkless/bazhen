import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { IconButton } from "./Button.tsx";

const draw = (label: string) =>
  renderToStaticMarkup(createElement(IconButton, { icon: "x", "aria-label": label }));

describe("IconButton", () => {
  it("is named by its label alone", () => {
    expect(draw("Close")).toContain('aria-label="Close"');
  });

  it.each(["", " ", "\t\n"])(
    "refuses a blank label (%j), which would leave it nameless",
    (label) => {
      expect(() => draw(label)).toThrow(/needs a label/);
    },
  );
});
