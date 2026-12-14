import { describe, expect, it } from "vitest";
import {
  coveringTest,
  declaredTokens,
  hasRuntimeCode,
  offTokenLines,
  signalChokepointFailures,
  suppressionFailures,
  terminalTokens,
  terminalTokenStrays,
} from "./check-standards.ts";

describe("coveringTest", () => {
  it("is the gallery's smoke test for a web story", () => {
    expect(coveringTest("apps/web/src/ui/Button.stories.tsx", {})).toBe(
      "tests/e2e/gallery.spec.ts",
    );
  });

  it("is the listed test for a listed file", () => {
    expect(
      coveringTest("apps/web/src/App.tsx", { "apps/web/src/App.tsx": "tests/e2e/a.spec.ts" }),
    ).toBe("tests/e2e/a.spec.ts");
  });

  it("is none for a web component, or for a story outside the web app", () => {
    expect(coveringTest("apps/web/src/ui/Button.tsx", {})).toBeUndefined();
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
