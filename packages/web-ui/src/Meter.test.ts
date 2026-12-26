import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { Meter } from "./Meter.tsx";

const draw = (value: number) =>
  renderToStaticMarkup(createElement(Meter, { value, tone: "caution", label: "Context used" }));

describe("Meter", () => {
  it("is a meter named by its label, in its tone, with the figure as text", () => {
    const markup = draw(41);
    expect(markup).toMatch(/^<div [^>]*role="meter"/);
    expect(markup).toContain('aria-label="Context used"');
    expect(markup).toContain('data-tone="caution"');
    expect(markup).toContain('<span class="meter-figure">41%</span>');
  });

  it("says its figure in the caller's words, to a screen reader too", () => {
    const figure = "41% · 123k of 300k tokens";
    const props = { value: 41, tone: "neutral", label: "Context used", figure } as const;
    const markup = renderToStaticMarkup(createElement(Meter, props));
    expect(markup).toContain(`aria-valuetext="${figure}"`);
    expect(markup).toContain(`<span class="meter-figure">${figure}</span>`);
  });

  it("fills its track as far as the value, kept within 0 and 100", () => {
    expect(draw(41)).toContain('style="width:41%"');
    expect(draw(140)).toContain('style="width:100%"');
    expect(draw(-5)).toContain('style="width:0%"');
  });
});
