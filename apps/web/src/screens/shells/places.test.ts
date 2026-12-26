import { describe, expect, it } from "vitest";
import { otherPlaces } from "./places.ts";

/** What the menu lists, a line between groups as a dash. */
const listed = (...of: Parameters<typeof otherPlaces>) =>
  otherPlaces(...of).map((entry) => ("label" in entry ? entry.label : "-"));

const LAST = ["Home folder", "Other folder…"];
const project = (name: string, folder: string) => ({ name, folder });

describe("otherPlaces", () => {
  it("lists home and a typed folder where nothing else is known, No project being no place", () => {
    expect(listed([project("No project", "")], undefined, [])).toEqual(LAST);
  });

  it("lists once a folder of two projects, or one written with a slash at its end", () => {
    const projects = [project("wren", "/src/wren"), project("wren docs", "/src/wren/")];
    expect(listed(projects, "/src/larkspur", ["/src/larkspur/", "/src/wren", "/"])).toEqual([
      "wren",
      "-",
      "/",
      "-",
      ...LAST,
    ]);
  });

  it("lists a home used last as Home folder alone", () => {
    const used = ["/home/dev", "/Users/dev", "/root", "/home/dev/src"];
    expect(listed([], undefined, used)).toEqual(["/home/dev/src", "-", ...LAST]);
  });

  it("lists the five folders used last", () => {
    const used = ["/1", "/2", "/3", "/4", "/5", "/6"];
    expect(listed([], undefined, used)).toEqual(["/1", "/2", "/3", "/4", "/5", "-", ...LAST]);
  });
});
