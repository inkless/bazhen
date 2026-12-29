import type { MenuItemConstructorOptions } from "electron";
import type { MenuAsk } from "./menu-asks.ts";

/** What the person can pick in the menu that the app does itself. */
export type Picked = MenuAsk | "computers";

/** What the app does differently from one system to another. */
export interface Manners {
  /** The application menu, whose own items do what `does` does; null for none. */
  readonly menu: ((does: (picked: Picked) => void) => MenuItemConstructorOptions[]) | null;
  /** Whether closing the window hides it, leaving its count and notifications on. */
  readonly hidesOnClose: boolean;
  readonly spellcheck: boolean;
}

// The app's own items show no key: a chord the menu holds is lost to the page, whose config.toml may
// have given it to something else.
const macMenu = (does: (picked: Picked) => void): MenuItemConstructorOptions[] => [
  {
    label: "Bazhen",
    submenu: [
      { role: "about" },
      { type: "separator" },
      { label: "Settings…", click: () => does("settings") },
      { label: "Manage Computers…", click: () => does("computers") },
      { label: "Reload config.toml", click: () => does("config.reload") },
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
  { label: "View", submenu: [{ label: "Reload Page", click: () => does("page.reload") }] },
  {
    label: "Window",
    submenu: [{ role: "minimize" }, { role: "togglefullscreen" }],
  },
];

/** How the app behaves on `platform`. */
export const manners = (platform: NodeJS.Platform): Manners =>
  platform === "darwin"
    ? { menu: macMenu, hidesOnClose: true, spellcheck: true }
    : {
        // A menu bar takes Alt, and its accelerators Ctrl chords, from the terminals.
        menu: null,
        // Not every desktop shows an app that has no window, so a hidden one could be lost.
        hidesOnClose: false,
        // Chromium would fetch its dictionaries from the network.
        spellcheck: false,
      };
