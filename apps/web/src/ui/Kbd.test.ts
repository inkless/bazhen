import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { Kbd } from "./Kbd.tsx";

describe("Kbd", () => {
  it("shows the glyphs to the eye only, and gives screen readers the words", () => {
    const markup = renderToStaticMarkup(createElement(Kbd, { chord: "mod+k", apple: false }));
    expect(markup).toMatch(/^<kbd [^>]*class="kbd"/);
    expect(markup).toContain('<span aria-hidden="true">Ctrl+Shift+K</span>');
    expect(markup).toContain('<span class="visually-hidden">Control Shift K</span>');
  });
});
