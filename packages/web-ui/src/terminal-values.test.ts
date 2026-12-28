import { Colours } from "@bazhen/protocol/web";
import { describe, expect, test } from "vitest";
import {
  COLOURS,
  COLOURS_NAMES,
  contextIn,
  isColours,
  terminalColours,
} from "./terminal-values.ts";

const groundOf = (...asked: Parameters<typeof terminalColours>) =>
  terminalColours(...asked).get("color-terminal-bg")?.hex;
const namesIn = (colours: Colours) => [...terminalColours("light", colours).keys()].toSorted();

describe("the themes", () => {
  test("are the protocol's, each with a name to show", () => {
    expect(COLOURS).toEqual(Colours.options);
    expect(COLOURS.map((colours) => COLOURS_NAMES[colours])).toContain("Gruvbox");
  });

  test("are known by name, and nothing else is", () => {
    expect(["gruvbox", "bazhen", "Gruvbox", "toString", ""].map(isColours)).toEqual([
      true,
      true,
      false,
      false,
      false,
    ]);
  });

  test("have contexts by their names, and Bazhen's by none", () => {
    expect([contextIn("bazhen", "dark"), contextIn("gruvbox", "dark")]).toEqual([
      "dark",
      "gruvbox-dark",
    ]);
  });
});

describe("a terminal's colours", () => {
  test("are those of the theme asked for, on the side asked for", () => {
    expect(groundOf("dark", "gruvbox")).toBe("#1d2021");
    expect(groundOf("dark")).toBe(groundOf("dark", "bazhen"));
    expect(groundOf("light", "gruvbox")).not.toBe(groundOf("light"));
  });

  test("are as many in every theme", () => {
    for (const colours of COLOURS) expect(namesIn(colours)).toEqual(namesIn("bazhen"));
  });
});
