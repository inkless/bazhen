import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { Icon } from "./Icon.tsx";
import { ICONS, type IconName } from "./icons.generated.tsx";

const names = Object.keys(ICONS).filter((key): key is IconName => key in ICONS);
const draw = (props: Parameters<typeof Icon>[0]) =>
  renderToStaticMarkup(createElement(Icon, props));

describe("Icon", () => {
  it("draws the subset's shapes in the text's colour", () => {
    const markup = draw({ name: "check" });
    expect(markup).toContain('<path d="M20 6 9 17l-5-5"></path>');
    expect(markup).toContain('stroke="currentColor"');
    expect(markup).toContain('viewBox="0 0 24 24"');
    expect(markup).toContain('width="24" height="24"');
  });

  it("hides an icon with no label from assistive technology", () => {
    const markup = draw({ name: "x" });
    expect(markup).toContain('aria-hidden="true"');
    expect(markup).toContain('focusable="false"');
    expect(markup).not.toContain("role=");
    expect(markup).not.toContain("aria-label");
  });

  it("treats an empty label as none", () => {
    const markup = draw({ name: "x", label: "" });
    expect(markup).toContain('aria-hidden="true"');
    expect(markup).not.toContain("role=");
  });

  it("names an icon with a label, and shows it", () => {
    const markup = draw({ name: "diamond", label: "Needs you" });
    expect(markup).toContain('role="img"');
    expect(markup).toContain('aria-label="Needs you"');
    expect(markup).not.toContain("aria-hidden");
  });

  it("is medium unless it says small, and each size has its class", () => {
    expect(draw({ name: "plus" })).toContain('class="icon icon-md"');
    expect(draw({ name: "plus", size: "sm" })).toContain('class="icon icon-sm"');
  });

  it("draws every icon of the subset", () => {
    expect(names.length).toBeGreaterThan(0);
    for (const name of names) expect(draw({ name })).toMatch(/<(path|circle|rect|line)/);
  });

  it("takes only the names of the generated set, which holds no other", () => {
    // Fails `make typecheck` if IconName widens to string, as a name the set lacks would then fit.
    const rejected: "not-an-icon" extends IconName ? never : true = true;
    expect(rejected).toBe(true);
    expect(names).not.toContain("not-an-icon");
  });
});
