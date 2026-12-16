import { describe, expect, it } from "vitest";
import {
  coarseDeclarations,
  frameUrl,
  indexUrl,
  parseView,
  rootDeclarations,
  sheetTokens,
  storyIndex,
} from "./gallery.ts";

const Story = () => null;

describe("the story index", () => {
  it("lists each named export as a story, under its file's title, with Storybook's id", () => {
    const index = storyIndex({
      "../ui/ToggleButton.stories.tsx": { default: { title: "ToggleButton" }, WithIcon: Story },
    });
    expect(index.map(({ id, title, name }) => ({ id, title, name }))).toEqual([
      { id: "toggle-button--with-icon", title: "ToggleButton", name: "With icon" },
    ]);
  });

  it("orders stories by title, then by name", () => {
    const index = storyIndex({
      "../ui/Tabs.stories.tsx": { default: { title: "Tabs" }, Selected: Story, Disabled: Story },
      "../ui/Button.stories.tsx": { default: { title: "Button" }, Variants: Story },
    });
    expect(index.map((s) => s.id)).toEqual([
      "button--variants",
      "tabs--disabled",
      "tabs--selected",
    ]);
  });

  it("keeps the story's own component to render", () => {
    const [only] = storyIndex({ "../a.stories.tsx": { default: { title: "A" }, Only: Story } });
    expect(only?.render).toBe(Story);
  });

  it("refuses a file whose default export has no title, naming the file", () => {
    expect(() => storyIndex({ "../ui/Bad.stories.tsx": { default: {}, Only: Story } })).toThrow(
      "../ui/Bad.stories.tsx",
    );
  });

  it("refuses a named export that isn't a component, naming the file and the export", () => {
    expect(() =>
      storyIndex({ "../ui/Tabs.stories.tsx": { default: { title: "Tabs" }, Args: { args: {} } } }),
    ).toThrow("../ui/Tabs.stories.tsx: Args is no story");
  });

  it("refuses two stories with one id, naming both files", () => {
    expect(() =>
      storyIndex({
        "../ui/A.stories.tsx": { default: { title: "Button" }, Rest: Story },
        "../fleet/B.stories.tsx": { default: { title: "button" }, Rest: Story },
      }),
    ).toThrow(/A\.stories\.tsx.*B\.stories\.tsx|B\.stories\.tsx.*A\.stories\.tsx/);
  });
});

describe("the gallery's address", () => {
  it("is the index, with no story chosen, when it names none", () => {
    expect(parseView("")).toEqual({ kind: "index", story: undefined, input: "fine" });
  });

  it("is the index on a chosen story, with coarse input when asked", () => {
    expect(parseView("?story=button--variants&input=coarse")).toEqual({
      kind: "index",
      story: "button--variants",
      input: "coarse",
    });
  });

  it("is one story's frame in one scheme", () => {
    expect(parseView("?frame=button--variants&scheme=dark")).toEqual({
      kind: "frame",
      story: "button--variants",
      scheme: "dark",
      input: "fine",
    });
  });

  it("is refused for a frame with no scheme, or one it doesn't know", () => {
    expect(parseView("?frame=button--variants")).toEqual({
      kind: "refused",
      reason: 'a frame needs scheme=light or scheme=dark, not ""',
    });
    expect(parseView("?frame=button--variants&scheme=dim").kind).toBe("refused");
  });

  it("is refused for an input it doesn't know", () => {
    expect(parseView("?story=a--b&input=pen")).toEqual({
      kind: "refused",
      reason: 'input is fine or coarse, not "pen"',
    });
  });

  it("is what the index's link reads back as", () => {
    expect(parseView(indexUrl("tabs--selected", "coarse"))).toEqual({
      kind: "index",
      story: "tabs--selected",
      input: "coarse",
    });
    expect(indexUrl("tabs--selected", "fine")).toBe("?story=tabs--selected");
  });

  it("is what a frame's link reads back as", () => {
    expect(parseView(frameUrl("tabs--selected", "light", "coarse"))).toEqual({
      kind: "frame",
      story: "tabs--selected",
      scheme: "light",
      input: "coarse",
    });
    expect(frameUrl("tabs--selected", "dark", "fine")).toBe("?frame=tabs--selected&scheme=dark");
  });
});

describe("the coarse input's tokens", () => {
  it("are the custom properties the stylesheet sets for a coarse pointer, and only those", () => {
    const css = `
      :root { --size-hit-min: 24px; --space-1: 4px; }
      @media (pointer: coarse) {
        :root { --size-hit-min: 44px; }
      }
      @media (prefers-reduced-motion: reduce) {
        :root { --duration-fast: 0ms; }
      }`;
    expect(coarseDeclarations(css)).toEqual([["--size-hit-min", "44px"]]);
  });
});

/** A stylesheet with tokens at its root and others in a media query, a theme and a nested rule. */
const SHEET = `
  :root { --space-2: 2px; --size-row: 36px; --space-4: 4px; --spacer: 1px; --space-Big: 9px; }
  @media (pointer: coarse) {
    :root { --space-8: 8px; --space-2: 3px; }
  }
  :root[data-theme="dark"] { --space-6: 6px; }
  :root { --space-4: 5px; .nested { --space-10: 10px; } }`;

describe("the stylesheet's root tokens", () => {
  it("are the declarations at the root itself, in order, in no media query, theme or rule", () => {
    expect(rootDeclarations(SHEET).map((d) => `${d.property}: ${d.value}`)).toEqual([
      "--space-2: 2px",
      "--size-row: 36px",
      "--space-4: 4px",
      "--spacer: 1px",
      "--space-Big: 9px",
      "--space-4: 5px",
    ]);
  });

  it("name a category's tokens once each, in order, and only names a token's shape", () => {
    expect(sheetTokens(SHEET, "space")).toEqual(["space-2", "space-4"]);
    expect(sheetTokens(SHEET, "size")).toEqual(["size-row"]);
  });
});
