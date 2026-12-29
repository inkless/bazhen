import type { MenuItemConstructorOptions } from "electron";
import { describe, expect, it } from "vitest";
import { type Picked, manners } from "./platform.ts";

/** Each menu's items: the system's by their role, and the app's own by what they say. */
const menuOf = (platform: NodeJS.Platform, does: (picked: Picked) => void = () => undefined) =>
  manners(platform).menu?.(does) ?? [];
const itemsIn = ({ submenu }: MenuItemConstructorOptions) =>
  Array.isArray(submenu) ? submenu : [];
const pressAll = (items: readonly MenuItemConstructorOptions[]) => {
  for (const { click } of items) if (click !== undefined) Reflect.apply(click, null, []);
};
const said = (platform: NodeJS.Platform) =>
  menuOf(platform).map((one) => [
    one.label,
    itemsIn(one).map(({ role, label, type }) => role ?? label ?? type),
  ]);

describe("manners", () => {
  it("gives a Mac the menus a Mac app must have, with the app's own items beside them", () => {
    expect(said("darwin")).toEqual([
      [
        "Bazhen",
        [
          "about",
          "separator",
          "Settings…",
          "Manage Computers…",
          "Reload config.toml",
          "separator",
          "hide",
          "hideOthers",
          "unhide",
          "separator",
          "quit",
        ],
      ],
      ["Edit", ["undo", "redo", "separator", "cut", "copy", "paste", "selectAll"]],
      ["View", ["Reload Page"]],
      ["Window", ["minimize", "togglefullscreen"]],
    ]);
  });

  it("has each of its own items do its one thing, on no key, which the page would lose", () => {
    const picked: Picked[] = [];
    const own = menuOf("darwin", (what) => picked.push(what))
      .flatMap(itemsIn)
      .filter(({ click }) => click !== undefined);
    pressAll(own);
    expect(picked).toEqual(["settings", "computers", "config.reload", "page.reload"]);
    expect(own.map(({ accelerator }) => accelerator)).toEqual(own.map(() => undefined));
  });

  it("gives every other system no menu, so each chord reaches the page", () => {
    expect([manners("linux").menu, manners("win32").menu]).toEqual([null, null]);
  });

  it("hides the closed window only where the Dock brings it back", () => {
    expect([manners("darwin").hidesOnClose, manners("linux").hidesOnClose]).toEqual([true, false]);
  });

  it("checks spelling only where the system does it, with nothing to download", () => {
    expect([manners("darwin").spellcheck, manners("linux").spellcheck]).toEqual([true, false]);
  });
});
