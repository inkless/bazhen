import { describe, expect, it } from "vitest";
import page from "../../../../../docs/keys.md?raw";
import { APP_KEY_TABLE, PROJECT_PLACES } from "./table.ts";

/** The first cell of each row of the page's table of actions. */
const cells = (page.split("\n## Actions\n")[1] ?? "")
  .split("\n## ")[0]
  ?.split("\n")
  .filter((line) => line.startsWith("| `"))
  .map((line) => line.split("|")[1] ?? "");

/** The actions a cell names, the projects' as a range. */
const named = (cell: string) =>
  cell.includes("` to `")
    ? PROJECT_PLACES.map((place) => `project.${place}`)
    : [...cell.matchAll(/`"?([^`"]+)"?`/g)].map((match) => String(match[1]));

const documented = (of: (cell: string) => boolean) => (cells ?? []).filter(of).flatMap(named);

describe("docs/keys.md", () => {
  it("names every action the app has, and no other", () => {
    expect(documented(() => true).toSorted()).toEqual(
      APP_KEY_TABLE.map(({ action }) => action).toSorted(),
    );
  });

  it("says of each action without a key, and of no other, that it has none by default", () => {
    const without = APP_KEY_TABLE.filter(
      ({ chords, desktopChords = [] }) => chords.length + desktopChords.length === 0,
    );
    expect(documented((cell) => cell.includes("no key by default")).toSorted()).toEqual(
      without.map(({ action }) => action).toSorted(),
    );
  });
});
