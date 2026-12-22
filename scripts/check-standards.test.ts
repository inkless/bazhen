import { describe, expect, it } from "vitest";
import {
  caseClashFailures,
  coveringTest,
  declaredTokens,
  hasRuntimeCode,
  layerStrays,
  offClassBreakpoints,
  offTokenLines,
  primitiveReaders,
  signalChokepointFailures,
  sizeClasses,
  storyGaps,
  suppressionFailures,
  terminalTokens,
  terminalTokenStrays,
} from "./check-standards.ts";
import { MATRIX } from "./lint-config.ts";

describe("coveringTest", () => {
  it("is the gallery's smoke test for a web story, the design system's or the app's", () => {
    expect([
      coveringTest("packages/web-ui/src/Button.stories.tsx", {}),
      coveringTest("apps/poc/src/terminal/terminal.stories.tsx", {}),
    ]).toEqual(["tests/e2e/gallery.spec.ts", "tests/e2e/gallery.spec.ts"]);
  });

  it("is the listed test for a listed file", () => {
    expect(
      coveringTest("apps/poc/src/App.tsx", { "apps/poc/src/App.tsx": "tests/e2e/a.spec.ts" }),
    ).toBe("tests/e2e/a.spec.ts");
  });

  it("is none for a web component, or for a story outside the web app", () => {
    expect(coveringTest("packages/web-ui/src/Button.tsx", {})).toBeUndefined();
    expect(coveringTest("packages/protocol/src/a.stories.tsx", {})).toBeUndefined();
  });
});

describe("hasRuntimeCode", () => {
  it("is false for a type-only module", () => {
    expect(hasRuntimeCode("// a comment\nexport type Id = string;\ninterface X { a: 1 }\n")).toBe(
      false,
    );
  });

  it("is false for a module of re-exports", () => {
    expect(hasRuntimeCode('export * from "./a.ts";\nexport { b } from "./b.ts";\n')).toBe(false);
  });

  it("is true for a module with a function", () => {
    expect(hasRuntimeCode("export function f(): number { return 1; }\n")).toBe(true);
  });

  it("keeps a string that contains //", () => {
    expect(hasRuntimeCode('export const url = "http://localhost";\n')).toBe(true);
  });
});

const tokens = declaredTokens(":root {\n  --color-text: light-dark(a, b);\n  --space-2: 8px;\n}");
const css = (body: string) => offTokenLines(`.x {\n${body}\n}`, "css", tokens).map((f) => f.line);
const script = (line: string) => offTokenLines(line, "script", tokens).length;

describe("primitiveReaders", () => {
  const reads = 'import made from "@bazhen/web-ui/tokens.generated.primitives.json";\n';
  const readers = (files: string[], source = reads) =>
    primitiveReaders(Object.fromEntries(files.map((file) => [file, source]))).map(
      (failure) => failure.split(":")[0],
    );

  it("flags a screen, a screen's story, a component and a module that read the primitives", () => {
    const files = [
      "apps/web/src/screens/Needs.tsx",
      "apps/web/src/screens/Needs.stories.tsx",
      "packages/web-ui/src/Button.tsx",
      "packages/web-ui/src/token-values.ts",
    ];
    const path = "@bazhen/web-ui/tokens.generated.primitives.json";
    const forms = [reads, `export { default } from "${path}";\n`, `void import("${path}");\n`];
    expect(forms.map((form) => readers(files, form))).toEqual(forms.map(() => files));
  });

  it("allows a design system story to read them, and any file to mention them in a comment", () => {
    const screen = "apps/web/src/screens/Needs.tsx";
    const story = "packages/web-ui/src/colours.stories.tsx";
    expect(readers([story, screen])).toEqual([screen]);
    expect(readers([screen], `// ${reads}`)).toEqual([]);
  });
});

describe("offTokenLines in CSS", () => {
  it("passes a rule that uses only semantic tokens and colour keywords", () => {
    expect(css("  color: var(--color-text);\n  padding: var(--space-2);")).toEqual([]);
    expect(css("  background: transparent;\n  border: 1px solid currentcolor;")).toEqual([]);
  });

  it("flags a literal colour, however it is written", () => {
    for (const value of ["#e5a50a", "rgb(0 0 0)", "oklch(0.5 0.1 20)", "red", "light-dark(a, b)"]) {
      expect({ value, lines: css(`  color: ${value};`) }).toEqual({ value, lines: [2] });
    }
    expect(css("  background: color-mix(in srgb, var(--color-text) 10%, transparent);")).toEqual([
      2,
    ]);
    expect(css(`  background: url("data:image/svg+xml,<svg fill='%23ff0000'/>");`)).toEqual([2]);
  });

  it("flags a primitive or a token the token stylesheet doesn't define", () => {
    expect(css("  color: var(--color-neutral-12);")).toEqual([2]);
    expect(css("  color: var(--colour-text);")).toEqual([2]);
  });

  it("allows a system colour only under forced colours", () => {
    expect(css("  outline-color: Highlight;")).toEqual([2]);
    const forced =
      "@media (forced-colors: active) {\n  .x {\n    outline-color: Highlight;\n  }\n}";
    expect(offTokenLines(forced, "css", tokens)).toEqual([]);
  });

  it("reads selectors, selector lists over several lines and comments as no colour", () => {
    expect(css("  /* red, #fff */\n  color: var(--color-text);")).toEqual([]);
    const list =
      ".red:hover,\n.tan a,\n.fleet .agent[aria-current='true'] {\n  color: var(--color-text);\n}";
    expect(offTokenLines(list, "css", tokens)).toEqual([]);
  });

  it("names the line a declaration over several lines starts on", () => {
    expect(css("  color: var(--color-text);\n  background:\n    #fff;")).toEqual([3]);
  });
});

describe("offTokenLines in scripts and markup", () => {
  it("flags a colour in a style, a prop or an attribute", () => {
    expect(script('const c = "#ff0000";')).toBe(1);
    expect(script('<path fill="red" />')).toBe(1);
    expect(script("style={{ color: 'white' }}")).toBe(1);
    expect(script('style={{ border: "1px solid navy" }}')).toBe(1);
    expect(script('<img src="data:image/svg+xml,%23f00" />')).toBe(1);
  });

  it("flags a var() naming a primitive, an unknown token, or one computed at run time", () => {
    expect(script('style={{ color: "var(--color-blue-9)" }}')).toBe(1);
    expect(script("style={{ background: `var(--${name})` }}")).toBe(1);
    expect(script('style={{ color: "var(--color-text)" }}')).toBe(0);
  });

  it("leaves prose, identifiers and comments alone", () => {
    expect(script("const red = true;")).toBe(0);
    expect(script('<p>{"Mark the red line as done"}</p>')).toBe(0);
    expect(script("// #fff is white")).toBe(0);
  });
});

describe("sizeClasses", () => {
  it("reads each size class's width in px from the token stylesheet", () => {
    const sheet =
      ":root {\n  --size-class-medium: 600px;\n  --space-2: 8px;\n  --size-class-wide: 40rem;\n" +
      "  --size-class-large: 1200px;\n}";
    expect([...sizeClasses(sheet)]).toEqual([
      ["size-class-medium", 600],
      ["size-class-large", 1200],
    ]);
  });
});

describe("offClassBreakpoints", () => {
  const classes = new Set([600, 840, 1200]);
  const inCss = (sheet: string, kept?: Set<string>) =>
    offClassBreakpoints(sheet, "css", classes, kept);
  const inScript = (code: string) => offClassBreakpoints(code, "script", classes);

  it("passes a width query at a size class, in either syntax, and every other feature", () => {
    const sheet =
      "@media (width >= 600px) {\n  .a { width: min(480px, 100%); }\n}\n" +
      "@media (min-width: 840px) and (hover: hover) {\n  .b { color: inherit; }\n}\n" +
      "@media (600px <= width < 1200px) {\n  .c { color: inherit; }\n}\n" +
      "@media (forced-colors: active), (height < 500px) {\n  .d { color: inherit; }\n}\n" +
      "@media (pointer: coarse) and (height < 60rem) {\n  .e { color: inherit; }\n}\n";
    expect(inCss(sheet)).toEqual([]);
    expect(inScript("if (width > 0 && (width = 80)) draw(width);")).toEqual([]);
  });

  it("flags a width no size class has, or one in another unit, on its own line", () => {
    const sheet =
      ".a {\n  color: inherit;\n}\n\n@media (width >= 720px) {\n  .b { color: inherit; }\n}\n" +
      "@media (hover: hover),\n  (MIN-WIDTH: 37.5rem) {\n  .c { color: inherit; }\n}\n" +
      "@media (600px <= width < 839px) {\n  .d { color: inherit; }\n}\n" +
      "@import url(narrow.css) (width < 640px);\n";
    expect(inCss(sheet)).toEqual([
      { line: 5, text: "(width >= 720px)" },
      { line: 9, text: "(MIN-WIDTH: 37.5rem)" },
      { line: 12, text: "(600px <= width < 839px)" },
      { line: 15, text: "(width < 640px)" },
    ]);
  });

  it("reads a width query wherever a script writes one, however the strings around it are quoted", () => {
    const code =
      "const label = 'the dock\\'s side';\nexport const A = \"(width >= 720px)\";\n" +
      'const p = <p>Don\'t</p>;\nmatchMedia("screen and (max-width: 720px)");\n' +
      "export const B = '@media (WIDTH >= 720PX)';\n";
    expect(inScript(code)).toEqual([
      { line: 2, text: "(width >= 720px)" },
      { line: 4, text: "(max-width: 720px)" },
      { line: 5, text: "(WIDTH >= 720PX)" },
    ]);
    expect(inScript('matchMedia("(pointer: coarse)"); const s = "(min-width: 840px)";')).toEqual(
      [],
    );
    expect(inScript('const tip = "(set the width to 12 columns)";')).toEqual([]);
  });

  it("flags a width it can't read as a number in px", () => {
    expect(inScript("const W = 720;\nmatchMedia(`(width >= ${W}px)`);")).toEqual([
      { line: 2, text: "(width >= ${W}px)" },
    ]);
    expect(
      inCss("@media (width >= var(--size-class-medium)), (width >= calc(600px + 1px)) {\n}"),
    ).toEqual([
      { line: 1, text: "(width >= var(--size-class-medium))" },
      { line: 1, text: "(width >= calc(600px + 1px))" },
    ]);
  });

  it("keeps the widths a file is allowed as written, and no other", () => {
    const kept = new Set(["(width < 700px)"]);
    const sheet = "@media (width < 700px), (height < 500px) {\n  .a { color: inherit; }\n}";
    expect(inCss(sheet, kept)).toEqual([]);
    expect(inCss(sheet)).toEqual([{ line: 1, text: "(width < 700px)" }]);
    expect(inCss("@media (width <= 700px) {\n}", kept)).toEqual([
      { line: 1, text: "(width <= 700px)" },
    ]);
  });

  it("reads a query in a comment as none", () => {
    expect(inCss("/* @media (width < 650px) { } */\n.a { color: inherit; }")).toEqual([]);
    const code =
      '// as "(width >= 720px)" did\n/**\n * (width >= 720px)\n */\n{/* (width >= 720px) */}';
    expect(inScript(code)).toEqual([]);
  });
});

describe("the terminal sets' tokens", () => {
  const sheet = [
    ":root {\n  --color-text: light-dark(a, b);\n}",
    '[data-terminal="dark"] {\n  --color-terminal-bg: #000;\n  --color-text: #fff;\n}',
    '[data-terminal="light"] {\n  --color-terminal-bg: #fff;\n}',
  ].join("\n");
  const terminal = terminalTokens(sheet);
  const strays = (selector: string) =>
    terminalTokenStrays(
      `${selector} {\n  background: var(--color-terminal-bg);\n}`,
      "css",
      terminal,
    ).length;

  it("are those declared under a terminal set's scope and nowhere else", () => {
    expect([...terminal]).toEqual(["color-terminal-bg"]);
  });

  it("are named in CSS only in a terminal set's scope or on its host", () => {
    expect(strays(".terminal-host")).toBe(0);
    expect(strays('[data-terminal="dark"] .xterm')).toBe(0);
    expect(strays(".agent-header")).toBe(1);
    expect(strays(".terminal-host-bar")).toBe(1);
    expect(terminalTokenStrays(".x {\n  color: var(--color-text);\n}", "css", terminal)).toEqual(
      [],
    );
  });

  it("are flagged in a script's string, which can't know what scope it lands in", () => {
    const line = 'style={{ background: "var(--color-terminal-bg)" }}';
    expect(terminalTokenStrays(line, "script", terminal)).toEqual([{ line: 1, text: line }]);
    expect(terminalTokenStrays("// var(--color-terminal-bg)", "script", terminal)).toEqual([]);
  });
});

describe("the signal chokepoints", () => {
  const CHOKEPOINTS = [
    "crates/bazhen-holder/src/guard.rs",
    "crates/bazhen-holder/src/linux.rs",
    "crates/bazhen-host-guard/src/lib.rs",
    "crates/bazhen-test-signal/src/lib.rs",
  ];
  const failures = (sources: Record<string, string>) =>
    signalChokepointFailures([...CHOKEPOINTS, ...Object.keys(sources)], (f) => sources[f] ?? "");

  it("names each raw signal call outside them, and where to send it instead", () => {
    expect(
      failures({
        "crates/bazhen-holder/tests/a.rs": "fn f() {}\nkill_process(pid, Signal::KILL);",
        "crates/bazhen-holder/src/b.rs": "unsafe { libc::killpg(g, 9) };",
        "scripts/c.ts": "process.kill(pid);",
      }),
    ).toEqual([expect.stringMatching(/^scripts\/c\.ts:1: .*process[.]kill.*bazhen_host_guard/)]);
  });
});

const line = (directive: string) => `const a = 1;\n// ${directive}\nconst b = 2;\n`;
const block = (directive: string) => `const a = 1;\n/* ${directive} */\nconst b = 2;\n`;
const inDoc = (directive: string) => `/**\n * Why.\n * ${directive}\n */\nconst b = 2;\n`;

describe("suppressionFailures", () => {
  const directives = [
    "oxlint-disable",
    "oxlint-disable-next-line bazhen/stdio-guard",
    "oxlint-disable-line no-console",
    "oxlint-enable",
    "eslint-disable",
    "eslint-disable-next-line no-console",
    "eslint-enable",
    "@ts-ignore",
    "@ts-expect-error",
    "@ts-nocheck",
    "biome-ignore lint: reason",
    "oxfmt-ignore",
    "prettier-ignore",
    "@TS-NOCHECK",
    "ESLint-Disable",
    "biome-ignore-all lint: reason",
    "biome-ignore-start lint",
  ];

  it.each(directives)("flags %s in a line comment, a block comment and a doc comment", (d) => {
    expect(suppressionFailures("a.ts", line(d))).toHaveLength(1);
    expect(suppressionFailures("a.ts", block(d))).toHaveLength(1);
    expect(suppressionFailures("a.ts", inDoc(d))).toHaveLength(1);
  });
});

const FOO = "packages/web-ui/src/Foo.tsx";
const fooUi = { [FOO]: "export function Foo() {\n  return null;\n}\n" };
const story = (
  imports: string,
  component: string,
  file = "packages/web-ui/src/Foo.stories.tsx",
) => ({
  [file]: `${imports}\n\nexport default { title: "Foo", component: ${component} } satisfies StoryMeta;\n`,
});
const refusal = (declaration: string) =>
  `${FOO}: \`${declaration}\` exports what the story check can't name. Export each component by ` +
  "its declaration (`export function Name`).";

describe("storyGaps", () => {
  it("names a component that no story covers, and the story file to add", () => {
    expect(storyGaps(fooUi, {})).toEqual([
      `${FOO}: Foo has no story. Add Foo.stories.tsx beside it whose default export is ` +
        "{ title, component: Foo } (docs/standards/ui.md, The gallery).",
    ]);
  });

  it("passes a component a story imports from its file and names as its component", () => {
    expect(storyGaps(fooUi, story('import { Foo } from "./Foo.tsx";', "Foo"))).toEqual([]);
    expect(
      storyGaps(
        fooUi,
        story(
          'import { Foo } from "@bazhen/web-ui/Foo.tsx";',
          "Foo",
          "apps/poc/src/x/foo.stories.tsx",
        ),
      ),
    ).toEqual([]);
  });

  it("follows an import renamed with as, and a default export imported by default", () => {
    expect(storyGaps(fooUi, story('import { Foo as Widget } from "./Foo.tsx";', "Widget"))).toEqual(
      [],
    );
    const ui = { [FOO]: "export default function Foo() {\n  return null;\n}\n" };
    expect(storyGaps(ui, story('import Widget from "./Foo.tsx";', "Widget"))).toEqual([]);
  });

  it("doesn't count a story of a same-named component from another file, or of none", () => {
    expect(storyGaps(fooUi, story('import { Foo } from "../x/Foo.tsx";', "Foo"))).toHaveLength(1);
    expect(storyGaps(fooUi, story('import { Bar as Foo } from "./Foo.tsx";', "Foo"))).toHaveLength(
      1,
    );
    expect(storyGaps(fooUi, story("const Foo = () => null;", "Foo"))).toHaveLength(1);
    expect(
      storyGaps(fooUi, {
        "packages/web-ui/src/Foo.stories.tsx":
          'import { Foo } from "./Foo.tsx";\nexport default { title: "Foo" };\nexport const A = () => <Foo />;\n',
      }),
    ).toHaveLength(1);
  });

  it("names each value export, and skips the types", () => {
    const ui = {
      [FOO]: [
        "export type FooProps = { a: string };",
        "export interface FooState {}",
        "export const FOO_SIZE = 3;",
        "export function Foo() {}",
        "export class FooModel {}",
      ].join("\n"),
    };
    expect(
      storyGaps(ui, story('import { Foo } from "./Foo.tsx";', "Foo")).map((g) => g.split(" ")[1]),
    ).toEqual(["FOO_SIZE", "FooModel"]);
  });

  it("refuses an export it can't name, so none goes unchecked", () => {
    expect(storyGaps({ [FOO]: "export { Foo };" }, {})).toEqual([refusal("export { Foo };")]);
    expect(storyGaps({ [FOO]: 'export * from "./Bar.tsx";' }, {})).toEqual([
      refusal('export * from "./Bar.tsx";'),
    ]);
    expect(storyGaps({ [FOO]: "export default memo(Foo);" }, {})).toEqual([
      refusal("export default memo(Foo);"),
    ]);
  });

  it("checks a file named like a generator's output that no generator writes", () => {
    expect(
      storyGaps({ "packages/web-ui/src/Sneaky.generated.tsx": "export function Sneaky() {}" }, {}),
    ).toEqual([
      "packages/web-ui/src/Sneaky.generated.tsx: Sneaky has no story. " +
        "Add Sneaky.generated.stories.tsx beside it whose default export is " +
        "{ title, component: Sneaky } (docs/standards/ui.md, The gallery).",
    ]);
  });

  it("reads a const enum by its own name", () => {
    expect(storyGaps({ [FOO]: "export const enum Size { Small }" }, {})).toEqual([
      `${FOO}: Size has no story. Add Foo.stories.tsx beside it whose default export is ` +
        "{ title, component: Size } (docs/standards/ui.md, The gallery).",
    ]);
  });

  it("says so when a story's default export isn't an object literal", () => {
    const file = "packages/web-ui/src/Foo.stories.tsx";
    const source =
      'import { Foo } from "./Foo.tsx";\nconst meta = { title: "Foo", component: Foo };\nexport default meta;\n';
    expect(storyGaps({}, { [file]: source })).toEqual([
      `${file}: its default export isn't an object literal, so the story check can't read its ` +
        "component. Write `export default { title, component } satisfies StoryMeta`.",
    ]);
  });

  it("refuses a value import from react other than a hook in a .ts file", () => {
    const ui = {
      "packages/web-ui/src/meter.ts": 'import { createElement, useState } from "react";\n',
    };
    expect(storyGaps(ui, {}).map((g) => g.split(", but")[0])).toEqual([
      "packages/web-ui/src/meter.ts: takes createElement from react",
    ]);
  });

  it("refuses a default or a namespace import of react in a .ts file", () => {
    const ui = {
      "packages/web-ui/src/a.ts": 'import React from "react";\n',
      "packages/web-ui/src/b.ts": 'import * as R from "react";\n',
    };
    expect(storyGaps(ui, {}).map((g) => g.split(", but")[0])).toEqual([
      "packages/web-ui/src/a.ts: takes a default import of react",
      "packages/web-ui/src/b.ts: takes a namespace import of react",
    ]);
  });

  it("refuses an import from react/jsx-runtime in a .ts file", () => {
    const ui = { "packages/web-ui/src/meter.ts": 'import { jsx } from "react/jsx-runtime";\n' };
    expect(storyGaps(ui, {}).map((g) => g.split(", but")[0])).toEqual([
      "packages/web-ui/src/meter.ts: takes an import from react/jsx-runtime",
    ]);
  });

  it("refuses a re-export and an import() in a .ts file", () => {
    const ui = {
      "packages/web-ui/src/meter.ts":
        'export { createElement } from "react";\nexport * from "./other.ts";\n' +
        'export const load = () => import("react");\n',
    };
    expect(storyGaps(ui, {}).map((g) => g.split(", but")[0])).toEqual([
      "packages/web-ui/src/meter.ts: takes a re-export from react",
      "packages/web-ui/src/meter.ts: takes a re-export from ./other.ts",
      "packages/web-ui/src/meter.ts: takes an import()",
    ]);
  });

  it("refuses a value a .ts file takes from any module but react, a .ts module and the tokens", () => {
    const ui = {
      "packages/web-ui/src/meter.ts":
        'import { createPortal } from "react-dom";\n' +
        'import { Button } from "react-aria-components";\n' +
        'import { Tabs } from "./Tabs.tsx";\n',
    };
    expect(storyGaps(ui, {}).map((g) => g.split(", but")[0])).toEqual([
      "packages/web-ui/src/meter.ts: takes an import from react-dom",
      "packages/web-ui/src/meter.ts: takes an import from react-aria-components",
      "packages/web-ui/src/meter.ts: takes an import from ./Tabs.tsx",
    ]);
  });

  it("lets a .ts file take ToastQueue from react-stately, which holds state and makes no element", () => {
    const ui = {
      "packages/web-ui/src/toasts.ts":
        'import { ToastQueue, type ToastState } from "react-stately";\n' +
        'import { ToastQueue as Queue } from "react-stately";\n',
    };
    expect(storyGaps(ui, {})).toEqual([]);
  });

  it("lets a .ts file take a bundled face's URL from its font folder, and no other asset", () => {
    const faces = {
      "packages/web-ui/src/font.ts":
        'import regular from "./font/JetBrainsMonoNFM-Regular.woff2";\n' +
        'import symbols from "./font/JetBrainsMonoNFM-Symbols.woff2";\n',
    };
    expect(storyGaps(faces, {})).toEqual([]);
    // Controls: a face from elsewhere, another asset in the folder, and a script beside the faces.
    const others = {
      "packages/web-ui/src/font.ts":
        'import far from "../font/Face.woff2";\n' +
        'import icon from "./font/icon.svg";\n' +
        'import { Face } from "./font/Face.tsx";\n',
    };
    expect(storyGaps(others, {}).map((g) => g.split(", but")[0])).toEqual([
      "packages/web-ui/src/font.ts: takes an import from ../font/Face.woff2",
      "packages/web-ui/src/font.ts: takes an import from ./font/icon.svg",
      "packages/web-ui/src/font.ts: takes an import from ./font/Face.tsx",
    ]);
  });

  it("refuses any other value a .ts file takes from react-stately", () => {
    const ui = {
      "packages/web-ui/src/a.ts": 'import { ToastQueue, useListState } from "react-stately";\n',
      "packages/web-ui/src/b.ts": 'import * as Stately from "react-stately";\n',
    };
    expect(storyGaps(ui, {}).map((g) => g.split(", but")[0])).toEqual([
      "packages/web-ui/src/a.ts: takes useListState from react-stately",
      "packages/web-ui/src/b.ts: takes an import from react-stately",
    ]);
  });

  it("reads an import with no space before its braces", () => {
    const ui = { "packages/web-ui/src/meter.ts": 'import{createElement}from"react";\n' };
    expect(storyGaps(ui, {}).map((g) => g.split(", but")[0])).toEqual([
      "packages/web-ui/src/meter.ts: takes createElement from react",
    ]);
  });

  it("lets a .ts file take hooks and types from react, and reads no export of it", () => {
    const ui = {
      "packages/web-ui/src/theme.ts":
        'import { useSyncExternalStore, type ReactNode } from "react";\n' +
        'import type { FC } from "react";\n' +
        "export const Meter = () => null;\nexport { applyTheme };\n",
    };
    expect(storyGaps(ui, {})).toEqual([]);
  });

  it("lets a .ts file take types from anywhere, and values from .ts modules and the tokens", () => {
    const ui = {
      "packages/web-ui/src/theme.ts":
        'import type { TuiTheme } from "@bazhen/protocol/web";\n' +
        'import { type Tab } from "react-aria-components";\n' +
        'import { deviceStorage, type DeviceStorage } from "../storage.ts";\n' +
        'import { tokenVar } from "./token-sheet.ts";\n' +
        'import generated from "./tokens.generated.json" with { type: "json" };\n' +
        'export type Token = keyof (typeof import("./tokens.generated.json"))["theme"];\n',
    };
    expect(storyGaps(ui, {})).toEqual([]);
  });

  it("leaves out stories, generated files, the story kit and files outside the package", () => {
    const exports = "export const ICONS = {};\n";
    expect(
      storyGaps(
        {
          "packages/web-ui/src/icons.generated.tsx": exports,
          "packages/web-ui/src/story-kit.tsx": exports,
          "packages/web-ui/src/Foo.stories.tsx": exports,
          "apps/poc/src/fleet/Fleet.tsx": exports,
          "packages/web-ui/src/theme.ts": exports,
          "packages/web-ui/src/Lamp.tsx": exports,
        },
        {},
      ),
    ).toEqual([
      "packages/web-ui/src/Lamp.tsx: ICONS has no story. Add Lamp.stories.tsx beside it whose " +
        "default export is { title, component: ICONS } (docs/standards/ui.md, The gallery).",
    ]);
  });
});

const emitsFailures = (files: string[]) =>
  caseClashFailures(files).filter((f) => f.includes(" emits "));

describe("caseClashFailures", () => {
  it("names two paths that differ only in case", () => {
    expect(caseClashFailures(["docs/README.md", "docs/Readme.md"])).toEqual([
      "docs/README.md and docs/Readme.md differ only in case, which a case-insensitive " +
        "filesystem, such as the macOS and Windows defaults, can't tell apart; rename one.",
    ]);
  });

  it("names two sources whose outputs are one once case is ignored", () => {
    expect(caseClashFailures(["web/gallery/gallery.ts", "web/gallery/Gallery.tsx"])).toEqual([
      "web/gallery/Gallery.tsx and web/gallery/gallery.ts compile to the same outputs, " +
        "web/gallery/Gallery.js and web/gallery/Gallery.d.ts, and differ in case in their name, which a " +
        "case-insensitive filesystem, such as the macOS and Windows defaults, can't tell apart; " +
        "rename one.",
    ]);
  });

  it("says when the folder, or both folder and name, is what differs in case", () => {
    expect(caseClashFailures(["Web/a.ts", "web/a.tsx"])).toEqual([
      "Web/a.ts and web/a.tsx compile to the same outputs, Web/a.js and Web/a.d.ts, and differ " +
        "in case in their folder, which a case-insensitive filesystem, such as the macOS and " +
        "Windows defaults, can't tell apart; rename one.",
      "Web/ and web/ are folders that differ only in case, which a case-insensitive filesystem, " +
        "such as the macOS and Windows defaults, can't tell apart; rename one.",
    ]);
    expect(caseClashFailures(["Web/A.ts", "web/a.js"])[0]).toContain(
      "differ in case in their folder and name",
    );
  });

  it("names two sources in one case that differ only in extension", () => {
    expect(caseClashFailures(["web/a.ts", "web/a.tsx"])).toEqual([
      "web/a.ts and web/a.tsx compile to the same outputs, web/a.js and web/a.d.ts; rename one.",
    ]);
  });

  it("refuses a TypeScript source beside a JavaScript one of its family", () => {
    expect(caseClashFailures(["web/a.ts", "web/A.js"])).toEqual([
      "web/A.js and web/a.ts compile to the same outputs, web/A.js and web/A.d.ts, and differ in " +
        "case in their name, which a case-insensitive filesystem, such as the macOS and Windows " +
        "defaults, can't tell apart; rename one.",
    ]);
    expect(caseClashFailures(["web/a.tsx", "web/a.jsx"])).toEqual([
      "web/a.jsx and web/a.tsx compile to the same outputs, web/a.js and web/a.d.ts; rename one.",
    ]);
  });

  it("names the module family's outputs for .mts and .mjs", () => {
    expect(caseClashFailures(["web/a.mts", "web/A.mjs"])).toEqual([
      "web/A.mjs and web/a.mts compile to the same outputs, web/A.mjs and web/A.d.mts, and differ " +
        "in case in their name, which a case-insensitive filesystem, such as the macOS and " +
        "Windows defaults, can't tell apart; rename one.",
    ]);
  });

  it("names the commonjs family's outputs for .cts and .cjs", () => {
    expect(caseClashFailures(["web/a.cts", "web/A.cjs"])[0]).toContain("web/A.cjs and web/A.d.cts");
  });

  it("passes sources of different output families, which emit different files", () => {
    expect(caseClashFailures(["web/a.ts", "web/A.mts"])).toEqual([]);
    expect(caseClashFailures(["web/a.ts", "web/A.cts"])).toEqual([]);
    expect(caseClashFailures(["web/a.mts", "web/A.cts"])).toEqual([]);
    expect(caseClashFailures(["web/a.ts", "web/a.mts", "web/a.cts"])).toEqual([]);
    expect(caseClashFailures(["web/a.ts", "web/a.mts", "web/A.mts"])).toEqual([
      "web/A.mts and web/a.mts differ only in case, which a case-insensitive filesystem, such " +
        "as the macOS and Windows defaults, can't tell apart; rename one.",
    ]);
  });

  it("names a file beside a folder that differs from it only in case", () => {
    expect(caseClashFailures(["docs/readme", "docs/Readme/a.md"])).toEqual([
      "docs/readme is a file and docs/Readme/ is a folder; they differ only in case, which a " +
        "case-insensitive filesystem, such as the macOS and Windows defaults, can't tell apart; " +
        "rename one.",
    ]);
    expect(caseClashFailures(["a/foo", "a/Foo/x.ts"])).toHaveLength(1);
    expect(caseClashFailures(["a/foo", "a/Foo/b/x.ts"])).toHaveLength(1);
  });

  it("names a file and folder once however many files the folder holds", () => {
    expect(caseClashFailures(["foo", "Foo/a.ts", "Foo/b.ts", "Foo/c/d.ts"])).toEqual([
      "foo is a file and Foo/ is a folder; they differ only in case, which a case-insensitive " +
        "filesystem, such as the macOS and Windows defaults, can't tell apart; rename one.",
    ]);
  });

  it("names two folders that differ only in case, which merge on a case-insensitive filesystem", () => {
    expect(caseClashFailures(["web/Foo/a.ts", "web/foo/b.ts"])).toEqual([
      "web/Foo/ and web/foo/ are folders that differ only in case, which a case-insensitive " +
        "filesystem, such as the macOS and Windows defaults, can't tell apart; rename one.",
    ]);
  });

  it("names a clashing folder once, not again for each folder inside it", () => {
    expect(caseClashFailures(["A/x/f.ts", "a/x/g.ts"])).toEqual([
      "A/ and a/ are folders that differ only in case, which a case-insensitive filesystem, " +
        "such as the macOS and Windows defaults, can't tell apart; rename one.",
    ]);
  });

  it("names the folders that clash within one parent, however many spellings another parent has", () => {
    expect(
      caseClashFailures(["A/b/x", "a/B/x", "a/b/x"]).filter((f) => f.includes("are folders")),
    ).toEqual([
      "A/ and a/ are folders that differ only in case, which a case-insensitive filesystem, " +
        "such as the macOS and Windows defaults, can't tell apart; rename one.",
      "a/B/ and a/b/ are folders that differ only in case, which a case-insensitive filesystem, " +
        "such as the macOS and Windows defaults, can't tell apart; rename one.",
    ]);
  });

  it("names each spelling of a file beside a folder", () => {
    expect(
      caseClashFailures(["Foo", "foo", "FOO/x"]).filter((f) => f.includes("is a file")),
    ).toEqual([
      "Foo is a file and FOO/ is a folder; they differ only in case, which a case-insensitive " +
        "filesystem, such as the macOS and Windows defaults, can't tell apart; rename one.",
      "foo is a file and FOO/ is a folder; they differ only in case, which a case-insensitive " +
        "filesystem, such as the macOS and Windows defaults, can't tell apart; rename one.",
    ]);
  });

  it("names only the clash among near-misses: other spellings, other parents, other names", () => {
    expect(
      caseClashFailures([
        "a",
        "a/foo",
        "b/Foo/x.ts",
        "c/Foo/a.ts",
        "c/Foo/b.ts",
        "docs/Readme.md",
        "docs/readme/a.md",
        "docs/foo.ts",
        "docs/Foo/a.ts",
        "x/baz",
        "x/Baz/y.ts",
      ]),
    ).toEqual([
      "x/baz is a file and x/Baz/ is a folder; they differ only in case, which a " +
        "case-insensitive filesystem, such as the macOS and Windows defaults, can't tell apart; " +
        "rename one.",
    ]);
  });

  it("names a declaration file beside a source of its family that emits it in another case", () => {
    expect(caseClashFailures(["web/a.d.ts", "web/A.ts"])).toEqual([
      "web/A.ts emits web/A.d.ts, and web/a.d.ts differs from it in case in its name, which a " +
        "case-insensitive filesystem, such as the macOS and Windows defaults, can't tell apart; " +
        "rename one.",
    ]);
    expect(caseClashFailures(["web/a.d.ts", "web/A.tsx"])).toHaveLength(1);
    expect(caseClashFailures(["web/a.d.ts", "web/A.js"])).toHaveLength(1);
    expect(caseClashFailures(["web/a.d.ts", "web/A.jsx"])).toHaveLength(1);
    expect(caseClashFailures(["web/a.d.mts", "web/A.mts"])).toEqual([
      "web/A.mts emits web/A.d.mts, and web/a.d.mts differs from it in case in its name, which " +
        "a case-insensitive filesystem, such as the macOS and Windows defaults, can't tell " +
        "apart; rename one.",
    ]);
    expect(caseClashFailures(["web/a.d.mts", "web/A.mjs"])).toHaveLength(1);
    expect(caseClashFailures(["web/a.d.cts", "web/A.cts"])).toHaveLength(1);
    expect(caseClashFailures(["web/a.d.cts", "web/A.cjs"])).toHaveLength(1);
  });

  it("says when the folder, or both folder and name, is what a declaration differs in", () => {
    expect(emitsFailures(["Web/a.ts", "web/a.d.ts"])).toEqual([
      "Web/a.ts emits Web/a.d.ts, and web/a.d.ts differs from it in case in its folder, which a " +
        "case-insensitive filesystem, such as the macOS and Windows defaults, can't tell apart; " +
        "rename one.",
    ]);
    expect(emitsFailures(["Web/A.ts", "web/a.d.ts"])[0]).toContain(
      "in case in its folder and name",
    );
  });

  it("names a declaration against the source that differs, not one of its own spelling", () => {
    expect(caseClashFailures(["web/a.ts", "web/A.tsx", "web/a.d.ts"]).join("\n")).toContain(
      "web/A.tsx emits web/A.d.ts, and web/a.d.ts differs",
    );
  });

  it("keys a declaration by the stem it follows, which may itself end in a source extension", () => {
    expect(
      caseClashFailures(["web/x.ts.d.ts", "web/X.ts", "web/a.js.d.ts", "web/A.js.ts"]),
    ).toEqual([
      "web/A.js.ts emits web/A.js.d.ts, and web/a.js.d.ts differs from it in case in its name, " +
        "which a case-insensitive filesystem, such as the macOS and Windows defaults, can't " +
        "tell apart; rename one.",
    ]);
  });

  it("passes a declaration file of the spelling its source emits, or of another family", () => {
    expect(
      caseClashFailures([
        "web/a.js",
        "web/a.d.ts",
        "web/b.ts",
        "web/c.d.ts",
        "web/D.mts",
        "web/d.d.ts",
        "web/E.cts",
        "web/e.d.mts",
        "web/F.mjs",
        "web/f.d.cts",
        "web/X.ts",
        "web/x.d.ts",
      ]),
    ).toEqual([
      "web/X.ts emits web/X.d.ts, and web/x.d.ts differs from it in case in its name, which a " +
        "case-insensitive filesystem, such as the macOS and Windows defaults, can't tell apart; " +
        "rename one.",
    ]);
  });

  it("passes a test beside its source, a stylesheet beside a component, and a name in two folders", () => {
    expect(
      caseClashFailures([
        "x/foo.ts",
        "x/foo.test.ts",
        "x/Gallery.tsx",
        "x/gallery.css",
        "y/foo.ts",
      ]),
    ).toEqual([]);
  });
});

describe("layerStrays", () => {
  it("passes the app's layers, its entry and their tests, and names a folder outside them or JSX in client/", () => {
    const held = [
      "apps/web/package.json",
      "apps/web/src/app.tsx",
      "apps/web/src/app.test.ts",
      "apps/web/src/app.medium.test.ts",
      "apps/web/src/main.tsx",
      "apps/web/src/client/client.ts",
      "apps/web/src/client/client.test.ts",
      "apps/web/src/screens/inbox/Inbox.tsx",
      "apps/web/src/shell/Shell.tsx",
      "apps/web/src/shell/shell.css",
      "apps/web/src/screens/inbox/inbox.css",
      "apps/poc/src/lib/a.ts",
    ];
    const stray = [
      "apps/web/src/lib/a.ts",
      "apps/web/src/util.ts",
      "apps/web/src/client/View.tsx",
      "apps/web/src/screen/a.tsx",
      "apps/web/src/screens/x.mts",
      "apps/web/src/subjects/x.cts",
      "apps/web/src/shell/x.jsx",
      "apps/web/src/client/x.jsx",
      "apps/web/src/client/x.mts",
      "apps/web/src/client/x.css",
      "apps/web/src/screens/a.json",
      "apps/web/src/app.css",
    ];
    expect(layerStrays([...held, ...stray], MATRIX).map((f) => f.split(":")[0])).toEqual(stray);
  });
});
