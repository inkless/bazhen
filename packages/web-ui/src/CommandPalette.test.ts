// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import { CommandPalette, type PaletteGroup } from "./CommandPalette.tsx";
import type { PaletteScope } from "./palette-scope.ts";

const AGENTS: PaletteScope = {
  key: "agents",
  char: "@",
  word: "agent",
  name: "Agents",
  what: "Agents in every project",
};
const ACTIONS: PaletteScope = {
  key: "actions",
  char: ">",
  word: "action",
  name: "Actions",
  what: "Actions and commands",
};

const roots: Root[] = [];

afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
  document.body.replaceChildren();
});

/** Agents and actions whose label holds the query, in the scope asked for. */
function finder(agents: readonly string[]) {
  return (query: string, scope: PaletteScope | undefined): PaletteGroup[] => {
    const match = (label: string) => label.includes(query);
    const groups = [
      {
        id: "agents",
        label: "Agent",
        items: agents.filter(match).map((id) => ({ id, label: id })),
      },
      {
        id: "actions",
        label: "Action",
        items: [{ id: "keys", label: "Keyboard shortcuts", chord: "mod+/" }].filter((a) =>
          match(a.label),
        ),
      },
    ];
    return groups.filter((g) => scope === undefined || g.id === scope.key);
  };
}

/** The palette, open, over `agents`; what it was asked and what it reported picked. */
function open(agents: readonly string[] = ["lark-lead", "fern-worker"]) {
  const picked: string[] = [];
  const container = document.body.appendChild(document.createElement("div"));
  const root = createRoot(container);
  roots.push(root);
  const draw = (list: readonly string[]) =>
    act(() =>
      root.render(
        createElement(CommandPalette, {
          isOpen: true,
          onOpenChange: () => undefined,
          label: "Go to",
          scopes: [ACTIONS, AGENTS],
          results: finder(list),
          onAction: (id) => picked.push(id),
          apple: false,
        }),
      ),
    );
  draw(agents);
  return { picked, redraw: draw };
}

const field = () => {
  const input = document.querySelector<HTMLInputElement>('input[aria-label="Go to"], input');
  if (input === null) throw new Error("No field is drawn.");
  return input;
};

/** Types `text` into the field in place of what it holds, as a person typing would. */
function type(text: string) {
  const input = field();
  act(() => {
    // React Aria reads typing forward from the browser's beforeinput, as it moves to the first row.
    input.dispatchEvent(
      new InputEvent("beforeinput", { inputType: "insertText", data: text, bubbles: true }),
    );
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")?.set?.call(input, text);
    input.dispatchEvent(new Event("input", { bubbles: true }));
  });
}

/** Presses `key` in the field. */
function press(key: string) {
  act(() => {
    field().dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true }));
    field().dispatchEvent(new KeyboardEvent("keyup", { key, bubbles: true, cancelable: true }));
  });
}

/** Each row's label, in order. */
const rows = () =>
  [...document.querySelectorAll('[role="menuitem"] [slot="label"], [role="menuitem"]')]
    .filter((el) => el.getAttribute("role") !== "menuitem")
    .map((el) => el.textContent);

/** What names `section`. */
const headingOf = (section: Element) =>
  document.getElementById(section.getAttribute("aria-labelledby") ?? "")?.textContent;

const chip = () => document.querySelector('button[aria-label^="Remove the"]');

const itemsOf = (labels: readonly string[]) => labels.map((id) => ({ id, label: id }));

/** The palette over one agent, "lark-lead", and the names that came last, for the query they are of. */
function late() {
  const picked: string[] = [];
  const asked: string[] = [];
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  roots.push(root);
  const answer = (of: string | null, names: readonly string[]) =>
    act(() =>
      root.render(
        createElement(CommandPalette, {
          isOpen: true,
          onOpenChange: () => undefined,
          label: "Go to",
          scopes: [ACTIONS],
          results: (query) => [
            {
              id: "agents",
              label: "Agent",
              items: itemsOf(["lark-lead"].filter((name) => query !== "" && name.includes(query))),
            },
            { id: "names", label: "Name", isLate: true, items: itemsOf(names) },
          ],
          isWaiting: (query) => query !== of,
          onSearch: (query) => asked.push(query),
          onAction: (id) => picked.push(id),
        }),
      ),
    );
  answer("", []);
  return { picked, asked, answer };
}

const active = () =>
  document.querySelector('[role="menuitem"][data-focused] [slot="label"]')?.textContent;
const said = () => document.querySelector('[role="dialog"]')?.textContent;

describe("CommandPalette", () => {
  it("shows each group's rows, a row's kind beside it and its key", () => {
    open();
    expect(rows()).toEqual(["lark-lead", "fern-worker", "Keyboard shortcuts"]);
    const last = [...document.querySelectorAll('[role="menuitem"]')].at(-1);
    expect(last?.textContent).toContain("Action");
    expect(last?.querySelector("kbd")?.textContent).toContain("Ctrl+Shift+/");
  });

  it("names each group's section by its kind", () => {
    open();
    const sections = [...document.querySelectorAll('[role="group"]')];
    expect(sections.map(headingOf)).toEqual(["Agent", "Action"]);
  });

  it("turns a scope's prefix into a chip and searches that scope for what follows", () => {
    open();
    type("@fern");
    expect([chip()?.getAttribute("aria-label"), field().value, rows()]).toEqual([
      "Remove the Agents filter",
      "fern",
      ["fern-worker"],
    ]);
  });

  it("removes the chip on Backspace in an empty field, and only then", () => {
    open();
    type("@f");
    press("Backspace");
    const kept = chip() !== null;
    type("");
    press("Backspace");
    expect([kept, chip(), rows()]).toEqual([
      true,
      null,
      ["lark-lead", "fern-worker", "Keyboard shortcuts"],
    ]);
  });

  it("lists its scopes on ?, and narrows to the one picked", () => {
    open();
    type("?");
    const listed = rows();
    press("Enter");
    expect([listed, chip()?.getAttribute("aria-label")]).toEqual([
      ["Actions", "Agents"],
      "Remove the Actions filter",
    ]);
  });

  it("reports the row the arrows reach when Enter is pressed", () => {
    const { picked } = open();
    type("r");
    press("ArrowDown");
    press("Enter");
    expect(picked).toEqual(["fern-worker"]);
  });

  it("says so when nothing matches", () => {
    open();
    type("zzz");
    expect(document.querySelector('[role="dialog"]')?.textContent).toContain("Nothing matches.");
  });

  it("keeps its rows while the pointer is over them, and redraws once it leaves", () => {
    const { redraw } = open(["lark-lead", "fern-worker"]);
    const list = document.querySelector(".command-palette-list");
    // React reads a pointer's entering and leaving from pointerover and pointerout.
    act(() => {
      list?.dispatchEvent(new PointerEvent("pointerover", { bubbles: true }));
    });
    redraw(["fern-worker", "lark-lead"]);
    const underPointer = rows();
    act(() => {
      list?.dispatchEvent(new PointerEvent("pointerout", { bubbles: true }));
    });
    redraw(["fern-worker", "lark-lead"]);
    expect([underPointer, rows()]).toEqual([
      ["lark-lead", "fern-worker", "Keyboard shortcuts"],
      ["fern-worker", "lark-lead", "Keyboard shortcuts"],
    ]);
  });

  describe("with rows that come late", () => {
    it("keeps Enter until they are there where nothing else is, then picks the first", () => {
      const { picked, asked, answer } = late();
      type("mail");
      press("Enter");
      expect([picked, said()?.includes("Searching…")]).toEqual([[], true]);
      answer("mail", ["old-mailbox", "mailbox.html"]);
      expect([picked, asked]).toEqual([["old-mailbox"], ["", "mail"]]);
      answer("mail", ["mailbox.html"]);
      expect(picked).toEqual(["old-mailbox"]);
    });

    it("lets go of Enter once more is typed, and keeps it when it is pressed again", () => {
      const { picked, answer } = late();
      type("mail");
      press("Enter");
      type("mailb");
      answer("mailb", ["old-mailbox"]);
      expect([picked, active()]).toEqual([[], "old-mailbox"]);
      type("mailbox.");
      press("Enter");
      answer("mailbox.", ["mailbox.html"]);
      expect(picked).toEqual(["mailbox.html"]);
    });

    it("picks at once what stands above them, past which no arrow goes until they come", () => {
      const { picked, answer } = late();
      type("la");
      answer("la", ["lantern"]);
      type("lark");
      press("ArrowDown");
      press("Enter");
      answer("lark", ["lark", "lark.md"]);
      expect([picked, active(), rows()]).toEqual([
        ["lark-lead"],
        "lark-lead",
        ["lark-lead", "lark", "lark.md"],
      ]);
    });

    it("shows those of the query before until then, and picks none of them", () => {
      const { picked, answer } = late();
      type("mail");
      answer("mail", ["old-mailbox"]);
      type("mailbox.");
      const row = document.querySelector<HTMLElement>('[role="menuitem"]');
      act(() => row?.click());
      press("ArrowDown");
      press("Enter");
      expect([rows(), row?.getAttribute("aria-disabled"), picked]).toEqual([
        ["old-mailbox"],
        "true",
        [],
      ]);
      answer("mailbox.", ["mailbox.html"]);
      expect(picked).toEqual(["mailbox.html"]);
    });

    it("puts them below the rows that the pointer holds", () => {
      const { answer } = late();
      type("lark");
      const list = document.querySelector(".command-palette-list");
      act(() => {
        list?.dispatchEvent(new PointerEvent("pointerover", { bubbles: true }));
      });
      answer("lark", ["lark.md"]);
      expect(rows()).toEqual(["lark-lead", "lark.md"]);
    });
  });
});
