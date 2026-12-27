import { describe, expect, it } from "vitest";
import { bundledLanguages, languageOf } from "./languages.ts";

describe("languageOf", () => {
  it.each([
    ["crates/merge/src/step.rs", "rust"],
    ["src/client/merge.ts", "typescript"],
    ["App.TSX", "tsx"],
    ["scripts/build.sh", "shellscript"],
    ["Cargo.lock", "toml"],
    ["docker/Dockerfile", "docker"],
    ["Makefile", "make"],
    ["config.yml", "yaml"],
    [".github/workflows/ci.yaml", "yaml"],
    ["docs/merging.md", "markdown"],
    // No ending, one of no language here, and names an object has of its own.
    ["LICENSE", "text"],
    ["make/rust", "text"],
    ["notes.constructor", "text"],
    ["constructor", "text"],
    ["a.zig", "text"],
  ])("reads %s as %s", (path, language) => {
    expect(languageOf(path)).toBe(language);
  });
});

it.each(Object.entries(bundledLanguages))("loads the grammar of %s", async (name, load) => {
  const { default: grammars } = await load();
  expect(grammars.map((grammar) => grammar.name)).toContain(name);
});
