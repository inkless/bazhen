import cpp from "@shikijs/langs/cpp";
import { expect, it } from "vitest";
import emptyGlsl from "./empty-glsl.ts";

it("goes by the name and the scope C++ asks for, and colours nothing", () => {
  const asked = cpp.find((grammar) => grammar.name === "cpp")?.embeddedLangs;
  const theirs = cpp.find((grammar) => grammar.name === "glsl");

  expect(emptyGlsl.map((grammar) => grammar.name)).toEqual(asked?.filter((l) => l === "glsl"));
  expect(emptyGlsl.map((grammar) => grammar.scopeName)).toEqual([theirs?.scopeName]);
  expect(emptyGlsl.flatMap((grammar) => grammar.patterns)).toEqual([]);
});
