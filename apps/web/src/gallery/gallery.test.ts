import { describe, expect, it } from "vitest";
import {
  applyInput,
  chosenBy,
  coarseDeclarations,
  filterGroups,
  frameUrl,
  groupsOf,
  parseView,
  storyIndex,
  themeInQuery,
  withInput,
} from "./gallery.ts";

const Story = () => null;

describe("the story index", () => {
  it("lists each named export as a story, under its file's title, with Storybook's id", () => {
    const index = storyIndex({
      "../../../../packages/web-ui/src/ToggleButton.stories.tsx": {
        default: { title: "ToggleButton" },
        WithIcon: Story,
      },
    });
    expect(index.map(({ id, title, name }) => ({ id, title, name }))).toEqual([
      { id: "toggle-button--with-icon", title: "ToggleButton", name: "With icon" },
    ]);
  });

  it("orders stories by title, then by name", () => {
    const index = storyIndex({
      "../../../../packages/web-ui/src/Tabs.stories.tsx": {
        default: { title: "Tabs" },
        Selected: Story,
        Disabled: Story,
      },
      "../../../../packages/web-ui/src/Button.stories.tsx": {
        default: { title: "Button" },
        Variants: Story,
      },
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
    expect(() =>
      storyIndex({
        "../../../../packages/web-ui/src/Bad.stories.tsx": { default: {}, Only: Story },
      }),
    ).toThrow("../../../../packages/web-ui/src/Bad.stories.tsx");
  });

  it("refuses a named export that isn't a component, naming the file and the export", () => {
    expect(() =>
      storyIndex({
        "../../../../packages/web-ui/src/Tabs.stories.tsx": {
          default: { title: "Tabs" },
          Args: { args: {} },
        },
      }),
    ).toThrow("../../../../packages/web-ui/src/Tabs.stories.tsx: Args is no story");
  });

  it("refuses two stories with one id, naming both files", () => {
    expect(() =>
      storyIndex({
        "../../../../packages/web-ui/src/A.stories.tsx": {
          default: { title: "Button" },
          Rest: Story,
        },
        "../fleet/B.stories.tsx": { default: { title: "button" }, Rest: Story },
      }),
    ).toThrow(/A\.stories\.tsx.*B\.stories\.tsx|B\.stories\.tsx.*A\.stories\.tsx/);
  });
});

const GROUPS = groupsOf(
  storyIndex({
    "../Button.stories.tsx": { default: { title: "Button" }, Variants: Story, WithKbd: Story },
    "../GoTo.stories.tsx": { default: { title: "GoTo", overlay: true }, Opened: Story },
    "../NeedRow.stories.tsx": { default: { title: "Need row" }, Kbd: Story, Refused: Story },
  }),
);

describe("the index's groups", () => {
  it("are one a title, each with its own stories", () => {
    expect(GROUPS.map(({ id, title, stories }) => [id, title, stories.map((s) => s.id)])).toEqual([
      ["button", "Button", ["button--variants", "button--with-kbd"]],
      ["go-to", "GoTo", ["go-to--opened"]],
      ["need-row", "Need row", ["need-row--kbd", "need-row--refused"]],
    ]);
  });

  it("say which stories draw an overlay open, as their file does", () => {
    const overlays = GROUPS.flatMap((g) => g.stories).filter((s) => s.overlay);
    expect(overlays.map((s) => s.id)).toEqual(["go-to--opened"]);
  });
});

const left = (query: string) =>
  filterGroups(GROUPS, query).flatMap((g) => g.stories.map((s) => s.id));

describe("the index's filter", () => {
  it("keeps the stories whose name holds the word, and drops a group left with none", () => {
    expect(left("kbd")).toEqual(["button--with-kbd", "need-row--kbd"]);
    expect(filterGroups(GROUPS, "kbd").map((g) => g.id)).toEqual(["button", "need-row"]);
  });

  it("keeps a whole group whose title matches, case and spaces aside", () => {
    expect(left("  BUTTON ")).toEqual(["button--variants", "button--with-kbd"]);
  });

  it("wants every word, from the title or the name", () => {
    expect(left("refused need")).toEqual(["need-row--refused"]);
    expect(left("refused button")).toEqual([]);
  });

  it("keeps everything when empty", () => {
    expect(filterGroups(GROUPS, "")).toEqual(GROUPS);
  });
});

const opens = (hash: string) => {
  const chosen = chosenBy(hash, GROUPS);
  return chosen && [chosen.group.id, chosen.story?.id];
};

describe("the index's hash", () => {
  it("opens the group it names", () => {
    expect(opens("#need-row")).toEqual(["need-row", undefined]);
  });

  it("opens a story's group at the story", () => {
    expect(opens("#need-row--refused")).toEqual(["need-row", "need-row--refused"]);
  });

  it("opens the first group when empty", () => {
    expect(opens("")).toEqual(["button", undefined]);
  });

  it("opens nothing when it names nothing", () => {
    expect(opens("#need")).toBeUndefined();
    expect(opens("#need-row--gone")).toBeUndefined();
  });
});

describe("the gallery's address", () => {
  it("is the index when it names no frame, with coarse input when asked", () => {
    expect(parseView("")).toEqual({ kind: "index", input: "fine" });
    expect(parseView("?input=coarse")).toEqual({ kind: "index", input: "coarse" });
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
    expect(parseView("?input=pen")).toEqual({
      kind: "refused",
      reason: 'input is fine or coarse, not "pen"',
    });
  });

  it("takes an input, and keeps the rest", () => {
    expect(withInput("?theme=dark", "coarse")).toBe("?theme=dark&input=coarse");
    expect(withInput("?theme=dark&input=coarse", "fine")).toBe("?theme=dark");
    expect(withInput("?input=coarse", "fine")).toBe("");
  });

  it("keeps the theme chosen, and the rest beside it", () => {
    let search = "?input=coarse";
    const storage = themeInQuery({ read: () => search, replace: (next) => (search = next) });
    expect(storage.read("theme")).toBeNull();
    storage.write("theme", "dark");
    expect(search).toBe("?input=coarse&theme=dark");
    expect(storage.read("theme")).toBe("dark");
    storage.write("theme", null);
    expect(search).toBe("?input=coarse");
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

  it("are set on the page under coarse input, and cleared under fine", () => {
    const set = new Map<string, string | null>();
    const style = {
      setProperty: (name: string, value: string | null) => void set.set(name, value),
      removeProperty: (name: string) => {
        set.delete(name);
        return "";
      },
    };
    applyInput("coarse", [["--size-hit-min", "44px"]], style);
    expect([...set]).toEqual([["--size-hit-min", "44px"]]);
    applyInput("fine", [["--size-hit-min", "44px"]], style);
    expect([...set]).toEqual([]);
  });
});
