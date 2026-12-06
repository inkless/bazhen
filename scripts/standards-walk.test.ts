// The walk on synthetic sources: what it counts as a read, and each construct it refuses because
// it would hide a read from it.

import { describe, expect, it } from "vitest";
import { liveLists, topLevel, unfollowed } from "./standards-walk.ts";

const SIGNAL_CHOKEPOINTS = "standards/signals.toml:SIGNAL_CHOKEPOINTS";
const COVERED_ELSEWHERE = "standards/tests.toml:COVERED_ELSEWHERE";
/** The lists `f` reads in a graph of `a.ts` holding `text`, and `b.ts` holding `b`. */
const readsOf = (text: string, b = "export function g() {}\n") =>
  liveLists(topLevel({ "a.ts": text, "b.ts": b }), "f");
/** The folder the synthetic modules below sit in. */
const R = "file:///r/";
/** A reader of `files`, by URL, that throws on any other. */
const readerOf = (files: Readonly<Record<string, string>>) => (url: URL) => {
  const text = files[url.href];
  if (text === undefined) throw new Error(`no ${url.href}`);
  return text;
};

describe("the walk", () => {
  it("counts a read in the family's function itself", () => {
    expect(
      readsOf("export function f() {\n  return STANDARDS_LISTS.COVERED_ELSEWHERE;\n}\n"),
    ).toEqual([COVERED_ELSEWHERE]);
  });

  it("counts every read in a binding, not only its first", () => {
    const text =
      "const S = [...STANDARDS_LISTS.COVERED_ELSEWHERE, ...STANDARDS_LISTS.SIGNAL_CHOKEPOINTS];\n" +
      "export function f() {\n  return S;\n}\n";
    expect(readsOf(text)).toEqual([SIGNAL_CHOKEPOINTS, COVERED_ELSEWHERE]);
  });

  it("walks on past a binding that reads a list, to the bindings it names", () => {
    const text =
      "const B = STANDARDS_LISTS.SIGNAL_CHOKEPOINTS;\nconst A = [...STANDARDS_LISTS.COVERED_ELSEWHERE, ...B];\n" +
      "export function f() {\n  return A;\n}\n";
    expect(readsOf(text)).toEqual([SIGNAL_CHOKEPOINTS, COVERED_ELSEWHERE]);
  });

  it("follows a name one file imports from the other, under another name", () => {
    const a = 'import { g as h } from "./b.ts";\nexport function f() {\n  return h();\n}\n';
    const b = "export function g() {\n  return STANDARDS_LISTS.COVERED_ELSEWHERE;\n}\n";
    expect(readsOf(a, b)).toEqual([COVERED_ELSEWHERE]);
  });

  it("refuses a read of STANDARDS_LISTS other than by a list's name", () => {
    expect(() =>
      readsOf('export function f() {\n  return STANDARDS_LISTS["COVERED_ELSEWHERE"];\n}\n'),
    ).toThrow('a.ts: STANDARDS_LISTS["COVERED_ELSEWHERE" is no read of a list by name');
    expect(() => readsOf("export function f() {\n  return STANDARDS_LISTS.NOPE;\n}\n")).toThrow(
      "a.ts: STANDARDS_LISTS.NOPE is no read of a list by name",
    );
  });

  it("refuses a top-level declaration of no single name, as destructuring binds", () => {
    expect(() => readsOf("const { COVERED_ELSEWHERE: V } = STANDARDS_LISTS;\n")).toThrow(
      "binds no single name",
    );
  });

  it("refuses a top-level declaration of a second name, though not a type's comma", () => {
    expect(() => readsOf("const a = 1, B = STANDARDS_LISTS.COVERED_ELSEWHERE;\n")).toThrow(
      "declares more than one name",
    );
    expect(readsOf("const m: Map<string, number> = new Map();\nexport function f() {}\n")).toEqual(
      [],
    );
  });

  it("refuses an import of the other file by namespace or by default", () => {
    expect(() => readsOf('import * as b from "./b.ts";\n')).toThrow(
      "imports b.ts other than by name",
    );
    expect(() => readsOf('import g from "./b.ts";\n')).toThrow("imports b.ts other than by name");
  });

  it("refuses a re-export from the other file, and an export under another name", () => {
    expect(() => readsOf('export { g } from "./b.ts";\n')).toThrow("re-exports from b.ts");
    expect(() => readsOf("const g = 1;\nexport { g as h };\n")).toThrow(
      "exports a name as another",
    );
  });

  it("refuses a top-level statement that declares nothing, but for the command's isMain", () => {
    const loop =
      "const S = new Set();\nconst Z = 1;\nfor (const x of STANDARDS_LISTS.COVERED_ELSEWHERE) S.add(x);\n" +
      "export function f() {\n  return S;\n}\n";
    expect(() => readsOf(loop)).toThrow("is a top-level statement that declares nothing");
    expect(() => readsOf("const S = [];\nS.push(...STANDARDS_LISTS.COVERED_ELSEWHERE);\n")).toThrow(
      "is a top-level statement that declares nothing",
    );
    expect(() =>
      readsOf("function g() {}\n{\n  S.push(...STANDARDS_LISTS.COVERED_ELSEWHERE);\n}\n"),
    ).toThrow("is a top-level statement that declares nothing");
    const fine =
      "const O = { a: 1 } as const;\nconst T: { a: 1 }[] = [];\n" +
      "function o(): { a: 1 } {\n  return O;\n}\nfunction p(): string | { a: 1 } {\n  return O;\n}\n" +
      "export function f() {}\n" +
      "if (isMain(import.meta)) {\n  f();\n}\n";
    expect(readsOf(fine)).toEqual([]);
  });

  it("refuses a top-level let or var, which a function the walk doesn't reach could set", () => {
    expect(() => readsOf("let LL = [];\n")).toThrow("declares state");
    expect(() => readsOf("var V = 1;\n")).toThrow("declares state");
  });

  it("refuses a dynamic import of the other file", () => {
    const text = 'export function f() {\n  return import("./b.ts").then((m) => m.g);\n}\n';
    expect(() => readsOf(text)).toThrow("a.ts imports b.ts dynamically");
  });

  it("finds a module the files reach that reads a list, or imports standards.ts", () => {
    const a = 'import { b } from "./b.ts";\nimport { STANDARDS_LISTS } from "./standards.ts";\n';
    const read = readerOf({
      [`${R}a.ts`]: a,
      [`${R}b.ts`]: 'import { c } from "./c.ts";\nexport const b = STANDARDS_LISTS;\n',
      [`${R}c.ts`]: 'export { readLists } from "./standards.ts";\n',
    });
    expect(unfollowed({ "a.ts": new URL("a.ts", R) }, read, topLevel({ "a.ts": a }))).toEqual([
      "/r/b.ts names STANDARDS_LISTS",
      "/r/c.ts imports standards.ts",
    ]);
  });

  it("finds a module the files reach that imports a list's reader back from one of them", () => {
    const a =
      'import { c } from "./c.ts";\nexport const L = STANDARDS_LISTS.COVERED_ELSEWHERE;\n' +
      "export function g() {}\n";
    const read = readerOf({
      [`${R}a.ts`]: a,
      [`${R}c.ts`]:
        'import { L, g as h } from "./a.ts";\nimport * as all from "./a.ts";\nexport const c = 1;\n',
    });
    expect(unfollowed({ "a.ts": new URL("a.ts", R) }, read, topLevel({ "a.ts": a }))).toEqual([
      "/r/c.ts imports L, which reads standards/tests.toml:COVERED_ELSEWHERE",
      "/r/c.ts imports a.ts other than by name",
    ]);
  });

  it("finds a module loaded by require, in the files or a module they reach", () => {
    const a = 'import { c } from "./c.ts";\nconst r = createRequire(import.meta.url);\n';
    const read = readerOf({
      [`${R}a.ts`]: a,
      [`${R}c.ts`]: 'export const c = require("./d.ts");\n',
    });
    expect(unfollowed({ "a.ts": new URL("a.ts", R) }, read, topLevel({ "a.ts": a }))).toEqual([
      "/r/a.ts loads a module by createRequire",
      "/r/c.ts loads a module by require",
    ]);
  });
});
