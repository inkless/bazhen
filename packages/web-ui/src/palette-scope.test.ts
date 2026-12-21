import { describe, expect, it } from "vitest";
import {
  HELP_SCOPE,
  hintFor,
  type PaletteScope,
  parseScope,
  placeholderFor,
  scopeRows,
} from "./palette-scope.ts";

const AGENTS: PaletteScope = {
  key: "agents",
  char: "@",
  word: "agent",
  name: "Agents",
  what: "Agents in every project",
};
const SHELLS: PaletteScope = {
  key: "shells",
  char: "$",
  word: "shell",
  name: "Shells",
  what: "Shells, yours and agents'",
};
const SCOPES = [AGENTS, SHELLS, HELP_SCOPE];

describe("parseScope", () => {
  it("narrows to the scope whose character starts the text, keeping what follows", () => {
    expect(parseScope("$build", SCOPES)).toEqual({ scope: SHELLS, query: "build" });
  });

  it("narrows by a scope's word or key and a colon, in any case", () => {
    expect([parseScope("Agent:lark", SCOPES), parseScope("SHELLS:x", SCOPES)]).toEqual([
      { scope: AGENTS, query: "lark" },
      { scope: SHELLS, query: "x" },
    ]);
  });

  it("drops the spaces typed after a prefix", () => {
    expect(parseScope("agent:  lark ", SCOPES)).toEqual({ scope: AGENTS, query: "lark " });
  });

  it("leaves text that starts with no prefix, or holds one later, unscoped", () => {
    expect([parseScope("lark@", SCOPES), parseScope("agents lark", SCOPES)]).toEqual([
      undefined,
      undefined,
    ]);
  });
});

describe("placeholderFor", () => {
  it("names each scope's character and the list's, with no scope chosen", () => {
    expect(placeholderFor([AGENTS, SHELLS])).toBe(
      "Go to anything, or type @ $ to narrow, ? for the list",
    );
  });

  it("says what a chosen scope searches", () => {
    expect(placeholderFor([AGENTS, SHELLS], AGENTS)).toBe("Search agents in every project");
  });
});

describe("scopeRows", () => {
  it("lists each scope with how to type its word", () => {
    expect(scopeRows([AGENTS, SHELLS], "")).toEqual([
      { scope: AGENTS, detail: "Agents in every project · or type agent:" },
      { scope: SHELLS, detail: "Shells, yours and agents' · or type shell:" },
    ]);
  });

  it("keeps the scopes whose name or word holds the query, case aside", () => {
    expect(scopeRows([AGENTS, SHELLS], " SHE").map((row) => row.scope)).toEqual([SHELLS]);
  });
});

describe("hintFor", () => {
  it("lists the prefixes while nothing is typed, and nothing once something is", () => {
    expect([hintFor([AGENTS, SHELLS], undefined, " "), hintFor([AGENTS], undefined, "la")]).toEqual(
      ["@ agents · $ shells · ? more", ""],
    );
  });

  it("says how to leave a chosen scope, typed in or not", () => {
    expect([hintFor([AGENTS], AGENTS, ""), hintFor([AGENTS], AGENTS, "la")]).toEqual([
      "Backspace on empty: search everything",
      "Backspace on empty: search everything",
    ]);
  });
});
