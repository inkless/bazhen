import { describe, expect, it } from "vitest";
import { pageFailures } from "./page-check.ts";

const HTML = '<!doctype html><script type="module" src="/assets/a.js"></script>';
const bytes = (text: string) => new TextEncoder().encode(text);
/** A page whose one script is `script`, with `more` beside it or in its place. */
const page = (script: string, more: Readonly<Record<string, string>> = {}) =>
  new Map(
    Object.entries({ "index.html": HTML, "assets/a.js": script, ...more }).map(
      ([name, text]) => [name, bytes(text)] as const,
    ),
  );
const failures = (script: string, more?: Readonly<Record<string, string>>) =>
  pageFailures(page(script, more));
/** What fails in a page with `held` in its icon.png. */
const inPng = (held: Uint8Array) => pageFailures(new Map([...page("a()"), ["icon.png", held]]));
/** A picture of one black pixel. */
const PNG = Buffer.from(
  "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAAAAAA6fptVAAAACklEQVR42mNgAAAAAgAB5Sfe/AAAAABJRU5ErkJggg==",
  "base64",
);

/** How each failure opens for a page that has `markup` in its index.html as well. */
const inMarkup = async (markup: string) =>
  (await failures("a()", { "index.html": HTML + markup })).map((f) => f.split(" ", 3).join(" "));

/** Minified code of half a million characters. */
const LONG = "var a=[1,2].map(e=>e+1);".repeat(20_000);

describe("the kill check on the built page", () => {
  it("passes a page that sends no signal and starts nothing", async () => {
    const script =
      'import{a}from"./b.js";var b=/`/;export const c=()=>fetch(`/v1/agents`).then(a);';
    const rest = {
      "index.html": `${HTML}<script>try{localStorage.getItem("theme")}catch{}</script>`,
      "assets/b.js": "export const a=e=>e.json(),b=typeof process<`u`&&process?.versions;",
      "assets/c.css": "a{color:red}",
      "build-id": "0f",
      "icon.svg": '<svg viewBox="0 0 1 1"><path d="M0 0"/></svg>',
    };
    expect(await failures(script, rest)).toEqual([]);
  });

  it.each([
    [
      "after an import from a bare name",
      'import{a}from"react";var e=()=>process.kill(4242,9);a(e);',
    ],
    [
      "after a string a keyword touches",
      'function a(){return"abc"}var e=()=>process.kill(4242,9);a(e);',
    ],
    ["of process imported whole", 'import e from"node:process";export const a=()=>e.kill(4242,9);'],
    ["taken out of process", 'import{a}from"react";var{kill:e}=process;a(()=>e(4242));'],
    ["at the end of a long file", LONG.concat("process.kill(4242,9);")],
  ])("finds a kill in minified code: %s", async (_, script) => {
    expect(await failures(script)).toContainEqual(
      expect.stringMatching(/^assets\/a\.js: "(?:process|e)\.kill"|^assets\/a\.js: "\{ ?kill: ?e/),
    );
  });

  it.each([
    "kill ${a}",
    "kill -9 ${a}",
    "sh -c 'kill ${a}'",
    "${a}kill -9 ${a}",
    "\\u0003kill -9 ${a}\\r",
    "\\x03kill -9 4242\\r",
    "\u0003kill -9 4242\\r",
  ])("finds a kill in a line for a shell to run: %j", async (line) => {
    const [found, ...more] = await failures(`var b=a=>c(\`${line}\`);b(1);`);
    expect([found?.startsWith('assets/a.js: "a kill by '), more]).toEqual([true, []]);
  });

  it("passes a line for a shell that names no kill, or only the shell's own process", async () => {
    for (const line of ["ls ${a}", "skills ${a}", "kill $!"])
      expect(await failures(`var b=a=>c(\`${line}\`);b(1);`)).toEqual([]);
  });

  it("finds a program started, whatever the module is called there", async () => {
    const script = 'import e from"node:child_process";export const a=()=>e.exec(`id`);';
    expect(await failures(script)).toEqual(["assets/a.js: it names child_process"]);
  });

  it("finds one named in a file of any kind", async () => {
    const more = {
      "assets/a.woff2": "\0process.binding(1)",
      "a.css": "getBuiltinModule",
      "b.css": "var{execve:a}=process",
      "c.css": "process._debugProcess(a)",
      "d.css": 'import a from"node:cluster"',
      "licences.txt": "require(`cluster`)",
    };
    expect(await failures("a()", more)).toEqual([
      "assets/a.woff2: it names process.binding",
      "a.css: it names getBuiltinModule",
      "b.css: it names execve",
      "c.css: it names _debugProcess",
      "d.css: it names node:cluster",
      "licences.txt: it names require(`cluster",
    ]);
  });

  it("takes no text but the licences it knows by name", async () => {
    const known = ["licences.txt", "fonts/LICENSE.txt", "fonts/Geist-OFL.txt"];
    const other = [
      "a.txt",
      "assets/licences.txt",
      "licences.txt.txt",
      "xlicences.txt",
      "fonts/a.txt",
    ];
    const files = Object.fromEntries([...known, ...other].map((name) => [name, "a"]));
    expect(await failures("a()", files)).toEqual(
      other.map((name) => `${name}: a kind of file the check doesn't know`),
    );
  });

  it.each(["eval(a)", "(0,eval)(a)", "new Function(`a`,b)", "Function(b)"])(
    "refuses code made of text: %s",
    async (made) => {
      expect(await failures(`var b=a;${made};`)).toEqual([
        expect.stringMatching(/^assets\/a\.js: .* runs text as code$/),
      ]);
      expect(await failures(`var b="${made.replaceAll('"', "")}";`)).toEqual([]);
    },
  );

  it("reads the scripts in markup, and refuses one it can't read there", async () => {
    expect(await inMarkup("<script>process.abort()</script>")).toContain("index.html, script 2:");
    for (const at of ["src", "href", "xlink:href"])
      expect(await inMarkup(`<script ${at}="https://a.example/a.js"></script>`)).toEqual([
        "index.html: it loads",
      ]);
    for (const markup of [
      "<b onclick='a()'>",
      "<svg/onload=a()>",
      '<b title="a"onclick="a()">',
      '<b title=">" onclick="a()">',
      '<script src="/assets/a.js" onerror="a()"></script>',
      '<base href="https://a.example/">',
      '<a href="javascript:a()">',
      "<script>a()",
    ])
      expect(await inMarkup(markup)).toEqual(["index.html: a script"]);
  });

  it("passes comments, and a script in each form the build writes", async () => {
    const markup = `<!-- The page's ground. --><script>\nfor (let i = 0; i < 2; i++) a() && b;\nc(1 & d);e&&f;\n</script>
      <script type="module" crossorigin src="/assets/a.js"></script><!----><b title="a>b"></b>`;
    expect(await inMarkup(markup)).toEqual([]);
  });

  it.each(["</script x>", "</script/>", "</script\n\tx>", "</SCRIPT\n>"])(
    "ends a script where a browser does: %j",
    async (end) => {
      const markup = `<script>eval(a)${end}<script src="/gone.js"></script>`;
      expect(await inMarkup(markup)).toEqual(["index.html, script 2:", "index.html: it loads"]);
    },
  );

  it("reads a quoted value of a script's tag whole", async () => {
    expect(await inMarkup('<script title="a>b">eval(a)</script>')).toEqual([
      "index.html, script 2:",
    ]);
    expect(await inMarkup('<script title=">" src="/gone.js"></script>')).toEqual([
      "index.html: it loads",
    ]);
  });

  it.each([
    "<script src='/assets/a.js'></script>",
    "<script src=/assets/a.js></script>",
    '<script src="/assets&#47;a.js"></script>',
    '<script/src="/assets/a.js"></script>',
    "<x:script>a()</x:script>",
    '<script>a()</script title=">">',
    "<script>a()</script></script>",
    "<script>a()\n<!-- b\n</script>",
    '<script>a("<script>")</script>',
    "<textarea><script>//</textarea><b>\n</script>",
    '<script>a("&lt;")</script>',
    "<script>a&#40;b&#x29;</script>",
    "<!-- <script>a()</script> -->",
    "<!-- a --!><b></b> -->",
    "<!-- a",
  ])("refuses markup it can't read for certain: %j", async (markup) => {
    expect(await inMarkup(markup)).toEqual(["index.html: a script"]);
  });

  it.each(["<!-- a", "ab<!-- a"])(
    "refuses a file that is a comment with no end: %j",
    async (svg) => {
      expect(await failures("a()", { "icon.svg": svg })).toEqual([
        expect.stringMatching(/^icon\.svg: a script the check can't read, at "<!-- a"$/),
      ]);
    },
  );

  it("passes a PNG", async () => {
    expect(await inPng(PNG)).toEqual([]);
  });

  it("refuses a file named .png that doesn't begin as a PNG does", async () => {
    for (const held of [bytes("a()"), bytes("PNG"), PNG.subarray(0, 7), PNG.subarray(1), bytes("")])
      expect(await inPng(held)).toEqual(["icon.png: it doesn't begin as a PNG does"]);
  });

  it("finds a program's start named in a PNG", async () => {
    expect(await inPng(Buffer.concat([PNG, bytes("process.binding(1)")]))).toEqual([
      "icon.png: it names process.binding",
    ]);
  });

  it("passes over nothing: a file it can't read or doesn't know, or a page with no script", async () => {
    expect(await failures("var a=;")).toEqual([
      expect.stringMatching(/^assets\/a\.js: it can't be read as a script: /),
    ]);
    expect(await failures("a()", { "assets/a.wasm": "\0asm" })).toEqual([
      "assets/a.wasm: a kind of file the check doesn't know",
    ]);
    const latin = new Map([...page("a()"), ["assets/b.js", Uint8Array.of(0x22, 0xe9, 0x22)]]);
    expect(await pageFailures(latin)).toEqual(["assets/b.js: it isn't UTF-8"]);
    expect(await pageFailures(new Map([["a.css", bytes("a{}")]]))).toEqual([
      "There is no index.html.",
      "There is no script.",
    ]);
  });
});
