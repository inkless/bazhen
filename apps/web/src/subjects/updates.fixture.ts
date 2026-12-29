import type { Looking, Update } from "./updates.ts";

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

/** The view of the daily look, as the daemon serves it. */
export const updatesBody = (newer: Update | null, looking: Looking = "on") => ({
  fields: { looking, newer },
  lists: {},
});
