import type { MenuItemConstructorOptions } from "electron";

/** What the app does differently from one system to another. */
export interface Manners {
  /** The application menu; null for none. */
  readonly menu: readonly MenuItemConstructorOptions[] | null;
  /** Whether closing the window hides it, leaving its count and notifications on. */
  readonly hidesOnClose: boolean;
  readonly spellcheck: boolean;
}

// No New, Close or Reload: a chord the menu holds could be lost to the page.
const MAC_MENU: readonly MenuItemConstructorOptions[] = [
  {
    label: "Bazhen",
    submenu: [
      { role: "about" },
      { type: "separator" },
      { role: "hide" },
      { role: "hideOthers" },
      { role: "unhide" },
      { type: "separator" },
      { role: "quit" },
    ],
  },
  {
    label: "Edit",
    submenu: [
      { role: "undo" },
      { role: "redo" },
      { type: "separator" },
      { role: "cut" },
      { role: "copy" },
      { role: "paste" },
      { role: "selectAll" },
    ],
  },
  {
    label: "Window",
    submenu: [{ role: "minimize" }, { role: "togglefullscreen" }],
  },
];

/** How the app behaves on `platform`. */
export const manners = (platform: NodeJS.Platform): Manners =>
  platform === "darwin"
    ? { menu: MAC_MENU, hidesOnClose: true, spellcheck: true }
    : {
        // A menu bar takes Alt, and its accelerators Ctrl chords, from the terminals.
        menu: null,
        // Not every desktop shows an app that has no window, so a hidden one could be lost.
        hidesOnClose: false,
        // Chromium would fetch its dictionaries from the network.
        spellcheck: false,
      };
