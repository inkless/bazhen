// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it, vi } from "vitest";
import { DeviceContext } from "../../shell/device-settings.ts";
import { fakeDevice } from "../../shell/device-settings.fixture.ts";
import { fakeSubjects } from "../../subjects/subjects.fixture.ts";
import { SettingsScreen } from "./SettingsScreen.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
  document.body.replaceChildren();
  vi.restoreAllMocks();
});

/** The screen over a device holding `stored`. */
function open(...args: Parameters<typeof fakeDevice>) {
  const device = fakeDevice(...args);
  const { Provide } = fakeSubjects();
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  roots.push(root);
  const screen = createElement(
    DeviceContext,
    { value: device.store },
    createElement(SettingsScreen),
  );
  act(() => root.render(createElement(Provide, null, screen)));
  return device;
}

const group = (label: string) => document.querySelector(`[role=radiogroup][aria-label="${label}"]`);
const radios = (label: string) => [...(group(label)?.querySelectorAll("label") ?? [])];
/** The choices of `label` drawn as picked. */
const picked = (label: string) =>
  radios(label)
    .filter((radio) => radio.querySelector("input")?.checked)
    .map((radio) => radio.textContent);
const pick = (label: string, choice: string) =>
  act(() =>
    radios(label)
      .find((radio) => radio.textContent === choice)
      ?.querySelector("input")
      ?.click(),
  );

const font = () => {
  const input = document.querySelector<HTMLInputElement>("form input");
  if (input === null) throw new Error("no font field");
  return input;
};
/** The terminal keys' field, and its form's button `name`. */
const keys = () => {
  const area = document.querySelector("textarea");
  if (area === null) throw new Error("no field for keys");
  const button = (name: string) =>
    [...(area.form?.querySelectorAll("button") ?? [])].find((b) => b.textContent === name);
  return { area, press: (name: string) => act(() => button(name)?.click()) };
};
const typeKeys = (text: string) =>
  act(() => {
    Reflect.set(HTMLTextAreaElement.prototype, "value", text, keys().area);
    keys().area.dispatchEvent(new Event("input", { bubbles: true }));
  });

const type = (text: string) =>
  act(() => {
    // Through the prototype, past React's own tracking of the value, as typing sets it.
    Reflect.set(HTMLInputElement.prototype, "value", text, font());
    font().dispatchEvent(new Event("input", { bubbles: true }));
  });
const save = () =>
  act(() => {
    document
      .querySelector("form")
      ?.dispatchEvent(new Event("submit", { bubbles: true, cancelable: true }));
  });
const press = (name: string) =>
  act(() => [...document.querySelectorAll("button")].find((b) => b.textContent === name)?.click());
const problems = () =>
  [...document.querySelectorAll(".settings-problem")].map((p) => p.textContent);

/** What the font field says it did. */
const done = () => document.querySelector("form [role=status]")?.textContent;

describe("the settings screen", () => {
  it("applies a choice as it is picked, and forgets it for the default", () => {
    const { items } = open();
    const before = picked("Page theme");
    pick("Page theme", "Dark");
    pick("Terminal theme", "Light");
    const chosen = [picked("Page theme"), picked("Terminal theme"), Object.fromEntries(items)];
    pick("Page theme", "System");
    pick("Terminal theme", "Default");
    expect([before, chosen, items.size]).toEqual([
      ["System"],
      [["Dark"], ["Light"], { "bazhen.theme": "dark", "bazhen.terminalTheme": "light" }],
      0,
    ]);
  });

  it("offers the Option key only on Apple's platforms", () => {
    const agent = vi.spyOn(navigator, "userAgent", "get").mockReturnValue("X11; Linux x86_64");
    open();
    const elsewhere = group("Option key");
    agent.mockReturnValue("Macintosh; Intel Mac OS X 10_15_7");
    const { items } = open();
    pick("Option key", "Sends Alt");
    expect([elsewhere, items.get("bazhen.optionIsMeta")]).toEqual([null, "true"]);
  });

  it("saves the font only once asked to, and goes back to the default", () => {
    const { items } = open();
    type("Iosevka Term");
    const typed = items.size;
    save();
    const saved = items.get("bazhen.fontFamily");
    press("Use the default");
    expect([typed, saved, items.size, font().value]).toEqual([0, "Iosevka Term", 0, ""]);
  });

  it("takes a font saved empty for the default", () => {
    const { items } = open({ "bazhen.fontFamily": "Menlo" });
    type(" ");
    save();
    expect([items.size, problems()]).toEqual([0, []]);
  });

  it("stores nothing of a font it refuses, says why, and keeps what was typed", () => {
    const { items } = open({ "bazhen.fontFamily": "Menlo" });
    type("a,,b");
    save();
    expect([
      items.get("bazhen.fontFamily"),
      problems(),
      font().value,
      font().getAttribute("aria-invalid"),
    ]).toEqual(["Menlo", ["Not saved: an empty name between its commas."], "a,,b", "true"]);
  });

  it("shows stored values it can't use and why, and leaves them until they are replaced", () => {
    const bad = { "bazhen.terminalTheme": "blue", "bazhen.fontFamily": "a,,b" };
    const { items } = open(bad);
    const opened = [Object.fromEntries(items), picked("Terminal theme"), font().value, problems()];
    pick("Terminal theme", "Default");
    press("Use the default");
    expect([opened, items.size, problems()]).toEqual([
      [
        bad,
        [],
        "a,,b",
        [
          'What is stored can\'t be used, so the default applies: "blue" is not light or dark. Pick one to replace it.',
          "What is stored can't be used, so the default applies: an empty name between its commas.",
        ],
      ],
      0,
      [],
    ]);
  });

  it("saves the terminal keys as typed, lines and all, and forgets them for the default", () => {
    const { items, store } = open();
    const text = '{\n  "ctrl+j": "x"\n}';
    typeKeys(text);
    const typed = items.size;
    keys().press("Save");
    const saved = [items.get("bazhen.keyMap"), [...store.current().settings.keys]];
    keys().press("Use the default");
    expect([typed, saved, items.size, keys().area.value]).toEqual([
      0,
      [text, [["ctrl+j", "x"]]],
      0,
      "",
    ]);
  });

  it("names the line or the key of terminal keys it refuses, and not what one sends", () => {
    const { items } = open();
    typeKeys('{\n  "ctrl+j": "secret"\n  "ctrl+k": "x"\n}');
    keys().press("Save");
    const broken = problems();
    typeKeys('{"hyper+j": "secret"}');
    keys().press("Save");
    expect([broken, problems(), document.activeElement === keys().area, items.size]).toEqual([
      ["Not saved: not JSON: line 3 needs a comma or a } before what comes next."],
      ['Not saved: unknown chord "hyper+j".'],
      true,
      0,
    ]);
  });

  it("follows another tab, but for a font being typed", () => {
    const { otherTab } = open();
    act(() => otherTab("bazhen.fontFamily", "Menlo"));
    const followed = font().value;
    type("Iosevka");
    act(() => otherTab("bazhen.fontFamily", "Monaco"));
    expect([followed, font().value]).toEqual(["Menlo", "Iosevka"]);
  });

  it("keeps a refused font beside its reason when another tab stores a good one", () => {
    const { otherTab } = open({ "bazhen.fontFamily": "a,,b" });
    save();
    const refused = [font().value, problems()];
    act(() => otherTab("bazhen.fontFamily", "Menlo"));
    const kept = font().value;
    press("Use the default");
    expect([refused, kept, problems()]).toEqual([
      ["a,,b", ["Not saved: an empty name between its commas."]],
      "a,,b",
      [],
    ]);
  });

  it("says beside the font that it lasts only until the page closes", () => {
    open({}, { blocked: true });
    type("Menlo");
    save();
    expect(done()).toBe("Applied, but only until this page closes.");
  });

  it("says its default lasts, though the browser keeps no other change", () => {
    open({}, { blocked: true });
    pick("Page theme", "Dark");
    press("Use the default");
    expect(done()).toBe("Using the default.");
  });

  it("says beside the font that it was applied, or its default was", () => {
    open();
    type("Menlo");
    save();
    const saved = done();
    press("Use the default");
    expect([saved, done()]).toEqual(["Applied.", "Using the default."]);
  });

  it("says when the browser keeps none of it, though it applies", () => {
    open({}, { blocked: true });
    const before = problems();
    pick("Page theme", "Dark");
    expect([before, picked("Page theme"), problems()]).toEqual([
      [],
      ["Dark"],
      [expect.stringContaining("This browser isn't keeping your changes")],
    ]);
  });
});
