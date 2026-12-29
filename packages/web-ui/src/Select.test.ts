// @vitest-environment happy-dom
import { act, createElement, type ReactNode } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, describe, expect, it, vi } from "vitest";
import { Dialog } from "./Dialog.tsx";
import { Select, type SelectChoice, type SelectProps } from "./Select.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
// happy-dom's document isn't an instance of its window's Document, by which React Aria looks for the
// focus that is inside a popover, and takes it for the popover where it finds none.
Object.assign(globalThis, { Document: document.constructor });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
  document.body.replaceChildren();
  vi.unstubAllGlobals();
});

const FRUIT: readonly SelectChoice[] = [
  { id: "apple", label: "Apple" },
  { id: "pear", label: "Pear", note: "Ripe" },
  { id: "plum", label: "Plum", problem: "Can't be used: none are left.", startsGroup: true },
];
const FILTER: NonNullable<SelectProps<SelectChoice>["filter"]> = {
  label: "Filter fruit",
  find: (choices, typed) =>
    choices.filter(({ label }) => label.toLowerCase().includes(typed.toLowerCase())),
  none: "No fruit matches.",
};

/** Lets what a press asks for come, and focus go where it should, which takes React Aria two frames. */
const settle = () =>
  act(async () => {
    await new Promise((resolve) => setTimeout(resolve, 0));
    await new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve)));
  });

const inBasket = (props: { onOpenChange: () => void; children: ReactNode }) =>
  createElement(Dialog, { title: "Basket", isOpen: true, ...props });

/** The field, in a dialog where `inDialog` says so, and what draws it again with other props. */
async function draw(first: Partial<SelectProps<SelectChoice>> = {}, inDialog = false) {
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  roots.push(root);
  const chosen: string[] = [];
  const closed: boolean[] = [];
  const onOpenChange = () => void closed.push(true);
  const render = async (props: Partial<SelectProps<SelectChoice>>) => {
    const field = createElement(Select<SelectChoice>, {
      label: "Fruit",
      choices: FRUIT,
      selected: "pear",
      onSelect: ({ id }) => void chosen.push(id),
      ...props,
    });
    act(() => root.render(inDialog ? inBasket({ onOpenChange, children: field }) : field));
    await settle();
  };
  await render(first);
  return { chosen, closed, render };
}

const button = () => document.querySelector<HTMLButtonElement>("[aria-haspopup=listbox]");
/** What `element` controls, as a reader of the page finds it. */
const controlledBy = (element: Element | null) =>
  document.getElementById(element?.getAttribute("aria-controls") ?? "");
const list = () => controlledBy(button());
const options = () => [...document.querySelectorAll<HTMLElement>(".select-item")];
const names = () => options().map((o) => o.querySelector(".select-item-label")?.textContent);
const input = () => document.querySelector<HTMLInputElement>(".select-filter input");
const nameOf = (element: Element | null | undefined) =>
  document.getElementById(element?.getAttribute("aria-labelledby") ?? "")?.textContent;

const describing = (element: Element | undefined) =>
  document.getElementById(element?.getAttribute("aria-describedby") ?? "")?.textContent;

const press = async (element: HTMLElement | null | undefined) => {
  act(() => element?.click());
  await settle();
};
/** Presses what lies over the button, and the rest of the page, while the list is open. */
const pressOver = async () => {
  const over = document.querySelector('[data-testid="underlay"]');
  const how = { bubbles: true, button: 0, pointerType: "mouse" };
  act(() => {
    over?.dispatchEvent(new PointerEvent("pointerdown", how));
    over?.dispatchEvent(new PointerEvent("pointerup", how));
    over?.dispatchEvent(new MouseEvent("click", how));
  });
  await settle();
};
/** Presses `key` where focus is. */
const key = async (name: string) => {
  act(() => {
    for (const type of ["keydown", "keyup"]) {
      const event = new KeyboardEvent(type, { key: name, bubbles: true, cancelable: true });
      document.activeElement?.dispatchEvent(event);
    }
  });
  await settle();
};
/** The option the keys are on, by focus or, from the filter, by what it points at. */
const at = () => {
  const id = input()?.getAttribute("aria-activedescendant");
  const active = id == null ? document.activeElement : document.getElementById(id);
  return active?.querySelector(".select-item-label")?.textContent;
};
const type = async (text: string) => {
  act(() => {
    const data = { inputType: "insertText", data: text, bubbles: true };
    input()?.dispatchEvent(new InputEvent("beforeinput", data));
    // Past React's own setter on the element, which would hide the change from it.
    Reflect.set(HTMLInputElement.prototype, "value", text, input());
    input()?.dispatchEvent(new Event("input", { bubbles: true }));
  });
  await settle();
};

describe("Select", () => {
  it("says its label and what is chosen, and what describes it", async () => {
    await draw({ describedBy: "why" });
    expect([nameOf(button()), button()?.getAttribute("aria-describedby")]).toEqual([
      "Fruit: Pear",
      "why",
    ]);
  });

  it("opens the list it names, and closes it when pressed again", async () => {
    await draw();
    const seen = [list()?.childElementCount];
    await press(button());
    seen.push(list()?.childElementCount);
    await pressOver();
    seen.push(list()?.childElementCount);
    expect(seen).toEqual([undefined, 3, undefined]);
  });

  it("shows no list while it can't be used", async () => {
    const { render } = await draw();
    await press(button());
    const open = options().length;
    await render({ isDisabled: true });
    expect([open, options().length]).toEqual([3, 0]);
  });

  it("marks the one chosen, and opens with the keys on it", async () => {
    await draw();
    await press(button());
    expect([options().map((o) => o.getAttribute("aria-selected")), at()]).toEqual([
      ["false", "true", "false"],
      "Pear",
    ]);
  });

  it("goes to a choice by its first letters", async () => {
    await draw();
    await press(button());
    await key("a");
    expect(at()).toBe("Apple");
  });

  it("chooses by Enter, and gives the button focus back", async () => {
    const { chosen } = await draw();
    await press(button());
    await key("ArrowUp");
    await key("Enter");
    expect([chosen, options().length, document.activeElement === button()]).toEqual([
      ["apple"],
      0,
      true,
    ]);
  });

  it("closes when what is chosen is picked again, and reports nothing", async () => {
    const { chosen } = await draw();
    await press(button());
    await press(options()[1]);
    expect([chosen, options().length]).toEqual([[], 0]);
  });

  it("goes to one that can't be used and says why, but neither Enter nor a press takes it", async () => {
    const { chosen } = await draw();
    await press(button());
    await key("ArrowDown");
    const on = at();
    await key("Enter");
    await press(options()[2]);
    const plum = options()[2];
    expect([on, plum?.getAttribute("aria-disabled"), describing(plum), chosen]).toEqual([
      "Plum",
      "true",
      "Can't be used: none are left.",
      [],
    ]);
    await key("Escape");
    expect(options()).toEqual([]);
  });

  it("changes nothing by a letter or a side arrow on the closed button", async () => {
    const { chosen } = await draw();
    act(() => button()?.focus());
    for (const name of ["a", "ArrowLeft", "ArrowRight"]) await key(name);
    expect([chosen, options().length]).toEqual([[], 0]);
    await key("ArrowDown");
    expect(options()).toHaveLength(3);
  });

  it("closes alone on Escape, and leaves the dialog it is in open", async () => {
    const { closed } = await draw({}, true);
    await press(button());
    await key("Escape");
    expect([options().length, closed, document.activeElement === button()]).toEqual([0, [], true]);
  });

  it("narrows the list by what is typed, and takes the first left by Enter", async () => {
    const { chosen } = await draw({ filter: FILTER });
    await press(button());
    const focused = document.activeElement === input();
    await type("p");
    const left = names();
    await key("Enter");
    expect([focused, left, chosen]).toEqual([true, ["Apple", "Pear", "Plum"], ["apple"]]);
  });

  it("opens as it is drawn where it asks at once, over the dialog drawn with it", async () => {
    await draw({ defaultOpen: true, filter: FILTER }, true);
    expect([names().length, input()?.closest("[inert], [aria-hidden=true]")]).toEqual([3, null]);
  });

  it("gives its button focus as it closes, where it opened as it was drawn", async () => {
    await draw({ filter: FILTER, defaultOpen: true });
    const isFirstIn = document.activeElement === input();
    await key("Escape");
    expect([isFirstIn, list(), document.activeElement === button()]).toEqual([true, null, true]);
  });

  it("says that its filter chooses from the list under it", async () => {
    await draw({ filter: FILTER });
    await press(button());
    const field = input();
    expect(["role", "aria-expanded"].map((name) => field?.getAttribute(name))).toEqual([
      "combobox",
      "true",
    ]);
    expect(controlledBy(field)?.getAttribute("role")).toBe("listbox");
  });

  it("says that nothing fits, and starts with no filter each time it opens", async () => {
    await draw({ filter: FILTER });
    await press(button());
    await type("fig");
    const none = document.querySelector(".select-none")?.textContent;
    await key("Escape");
    await press(button());
    expect([none, input()?.value, names()]).toEqual([
      "No fruit matches.",
      "",
      ["Apple", "Pear", "Plum"],
    ]);
  });

  it("goes on by the arrows from the first left, and takes the one it is on", async () => {
    const { chosen } = await draw({ filter: FILTER });
    await press(button());
    await type("p");
    await key("ArrowDown");
    await key("Enter");
    expect(chosen).toEqual([]);
    await press(button());
    await type("a");
    await key("ArrowUp");
    await key("ArrowUp");
    await key("Enter");
    expect(chosen).toEqual(["apple"]);
  });

  it("takes none by Enter where the first left can't be used", async () => {
    const { chosen } = await draw({ filter: FILTER });
    await press(button());
    await type("plu");
    await key("Enter");
    expect([chosen, names()]).toEqual([[], ["Plum"]]);
  });

  it("leaves the filter alone on a touch screen, whose keyboard would cover the list", async () => {
    vi.stubGlobal("matchMedia", () => ({ matches: true, addEventListener: () => undefined }));
    await draw({ filter: FILTER });
    const touch = { bubbles: true, pointerType: "touch", width: 20, height: 20, detail: 1 };
    act(() => {
      for (const kind of ["pointerdown", "pointerup"]) {
        button()?.dispatchEvent(new PointerEvent(kind, touch));
      }
      button()?.dispatchEvent(new MouseEvent("click", touch));
    });
    await settle();
    expect([names().length, input() === null, document.activeElement === input()]).toEqual([
      3,
      false,
      false,
    ]);
  });

  it("keeps what is typed as the list changes under it", async () => {
    const { chosen, render } = await draw({ filter: FILTER });
    await press(button());
    await type("pe");
    const more = [{ id: "peach", label: "Peach" }, ...FRUIT];
    await render({ filter: FILTER, choices: more });
    expect([input()?.value, names(), document.activeElement === input(), chosen]).toEqual([
      "pe",
      ["Peach", "Pear"],
      true,
      [],
    ]);
  });

  it("gets no filter while it is open, as its list grows long", async () => {
    const { render } = await draw();
    await press(button());
    await render({ filter: FILTER });
    const open = [input(), at()];
    await key("Escape");
    await press(button());
    expect([open, input()?.placeholder]).toEqual([[null, "Pear"], "Filter fruit"]);
  });
});
