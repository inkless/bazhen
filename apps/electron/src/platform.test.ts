import { describe, expect, it } from "vitest";
import { manners } from "./platform.ts";

const roles = (platform: NodeJS.Platform) =>
  manners(platform).menu?.flatMap(({ submenu }) =>
    Array.isArray(submenu) ? submenu.flatMap(({ role }) => role ?? []) : [],
  );

describe("manners", () => {
  it("gives a Mac only the menu items a Mac app must have, none that takes a key of the page's", () => {
    expect(roles("darwin")).toEqual([
      "about",
      "hide",
      "hideOthers",
      "unhide",
      "quit",
      "undo",
      "redo",
      "cut",
      "copy",
      "paste",
      "selectAll",
      "minimize",
      "togglefullscreen",
    ]);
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
