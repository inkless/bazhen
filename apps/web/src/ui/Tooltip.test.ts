import { createElement, Fragment, type ReactNode } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, describe, expect, it, vi } from "vitest";
import { Button, type ButtonProps, IconButton } from "./Button.tsx";
import { Tooltip, type TooltipProps } from "./Tooltip.tsx";

const button = (text: string, kbd?: string) => {
  const props: ButtonProps = kbd === undefined ? { children: text } : { kbd, children: text };
  return createElement(Button, props);
};

/** A screen's own component that draws a Button, as a tooltip sees it. */
function Wrapped({ text, kbd }: { text: string; kbd: string }) {
  return button(text, kbd);
}

const draw = (text: string, trigger: ReactNode) => {
  const props: TooltipProps = { text, children: trigger };
  return renderToStaticMarkup(createElement(Tooltip, props));
};

/** Draws it twice, and returns what it drew and the reports it made. */
const twice = (text: string, trigger: () => ReactNode) => {
  const error = vi.spyOn(console, "error").mockImplementation(() => undefined);
  const markup = draw(text, trigger());
  draw(text, trigger());
  return { markup, reports: error.mock.calls.map((call) => String(call[0])) };
};

afterEach(() => {
  vi.restoreAllMocks();
});

// Each test takes a chord of its own, as a hint in a tooltip is reported once for each chord.
describe("Tooltip", () => {
  it("reports a Button it wraps that draws a key hint once, and still draws it", () => {
    const { markup, reports } = twice("Search", () => button("Search", "mod+k"));
    expect(markup).toContain("Search");
    expect(reports).toHaveLength(1);
    expect(reports[0]).toContain("key hint");
  });

  it("reports a key hint drawn by a component it wraps", () => {
    const { reports } = twice("Find", () => createElement(Wrapped, { text: "Find", kbd: "mod+f" }));
    expect(reports).toHaveLength(1);
    expect(reports[0]).toContain("mod+f");
  });

  it("reports a key hint drawn in a fragment it wraps", () => {
    const { reports } = twice("Open", () => createElement(Fragment, null, button("Open", "mod+o")));
    expect(reports).toHaveLength(1);
  });

  it("wraps a Button without a key hint, reporting nothing", () => {
    const { markup, reports } = twice("Start agent", () => button("Start agent"));
    expect(markup).toContain("Start agent");
    expect(reports).toEqual([]);
  });

  it("wraps an IconButton, reporting nothing", () => {
    const { reports } = twice("Close", () =>
      createElement(IconButton, { icon: "x", "aria-label": "Close" }),
    );
    expect(reports).toEqual([]);
  });

  it("wraps a Button whose chord an app refuses, which draws no hint, reporting nothing", () => {
    const { markup, reports } = twice("Close shell", () => button("Close shell", "mod+shift+w"));
    expect(markup).not.toContain('class="kbd"');
    expect(reports).toEqual([]);
  });
});
