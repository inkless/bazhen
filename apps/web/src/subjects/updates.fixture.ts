import type { Looking, ThisBazhen, Update } from "./updates.ts";

/** A newer version, as the daemon of an install by Homebrew tells of it. */
export const update = (more: Partial<Update> = {}): Update => ({
  version: "0.3.0",
  date: "2027-02-14",
  news: ["Update Bazhen with one press.", "Agents start twice as fast."],
  command: "brew upgrade bazhen",
  page: "https://github.com/inkless/bazhen/releases/tag/v0.3.0",
  closed: false,
  ...more,
});

/** A Bazhen that put itself in place. */
export const thisBazhen = (more: Partial<ThisBazhen> = {}): ThisBazhen => ({
  version: "0.1.0",
  folder: "/home/ada/.local/share/bazhen-versions/0.1.0",
  by: "bazhen",
  checkout: false,
  ...more,
});

/** The view of the daily look, as the daemon serves it. */
export const updatesBody = (
  newer: Update | null,
  looking: Looking = "on",
  runs: ThisBazhen | null = null,
) => ({
  fields: { looking, newer, this: runs, installed: null, going: null, failure: null },
  lists: {},
});
