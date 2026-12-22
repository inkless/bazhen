// Runs the config scripts/lint-config.ts generates, which `make lint` holds .oxlintrc.json to,
// through the real oxlint on fixture files laid out like the repository, so the import matrix is
// checked as oxlint applies it, not just as JSON. Then checks
// that no package.json declares a workspace package its area bans: pnpm lets a package import
// what it declares, so a banned dependency there would contradict the matrix.

import { spawnSync } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { config, MATRIX } from "./lint-config.ts";

const repo = fileURLToPath(new URL("..", import.meta.url));

const FIXTURES: Record<string, string> = {
  "packages/protocol/src/a.ts":
    'export { a } from "../../../apps/poc/src/api.ts";\n' +
    'export { b } from "../../poc/src/api.ts";\n',
  "tests/e2e/b.medium.test.ts":
    'export { readFileSync } from "node:fs";\nexport { poc } from "@bazhen/poc";\n',
  "packages/protocol/src/c.test.ts": 'export { readFileSync } from "node:fs";\n',
  "apps/poc/src/d.tsx": 'export { Button } from "react-aria-components";\n',
  "packages/web-ui/src/e.tsx": 'export { Button } from "react-aria-components";\n',
  "packages/web-ui/src/Menu.tsx":
    'export { UNSTABLE_Toast as Toast } from "react-aria-components";\n',
  "packages/web-ui/src/Toast.tsx":
    'export { UNSTABLE_Toast } from "react-aria-components";\n' +
    'export type { ToastQueue } from "react-stately";\n',
  "packages/web-ui/src/toasts.ts": 'export { ToastQueue } from "react-stately";\n',
  "packages/web-ui/src/Lazy.tsx":
    'export const toast = import("react-aria-components").then((m) => m.UNSTABLE_Toast);\n',
  "apps/poc/src/g.ts": "export const queue = import(`react-stately`);\n",
  "packages/web-ui/src/Popover.tsx": 'export { ToastQueue } from "react-stately";\n',
  "packages/web-ui/src/i.ts":
    'export { a } from "../../../apps/poc/src/api.ts";\nexport { poc } from "@bazhen/poc";\n',
  "packages/web-ui/src/y.ts": 'export const a = localStorage.getItem("k");\n',
  "apps/poc/src/f.ts": 'export { ToastQueue } from "react-stately";\n',
  "tests/e2e/u.spec.ts":
    'export { test } from "@playwright/test";\nexport { expect } from "@playwright/test";\n',
  "tests/e2e/v.ts": 'import * as playwright from "@playwright/test";\nexport { playwright };\n',
  "tests/e2e/w.spec.ts":
    'import t from "@playwright/test";\nimport { default as u } from "@playwright/test";\n' +
    "export { t, u };\n",
  "tests/e2e/page-base.ts": 'export { test } from "@playwright/test";\n',
  "tests/e2e/bare.spec.ts": 'export { test } from "./page-base.ts";\n',
  "tests/e2e/support/bare.ts": 'export { test } from "../page-base.ts";\n',
  "tests/e2e/bare-js.spec.ts": 'export { test } from "./page-base.js";\n',
  "tests/e2e/bare-stem.spec.ts": 'export { test } from "./page-base";\n',
  "tests/e2e/gallery.spec.ts": 'export { test } from "./page-base.ts";\n',
  "tests/e2e/page.ts": 'export { test } from "@playwright/test";\n',
  "apps/poc/src/z.ts":
    'export const a = localStorage.getItem("k");\n' +
    "export const b = window.sessionStorage;\n" +
    'export const c = globalThis["localStorage"];\n' +
    "export const { localStorage: d } = window;\n" +
    "export const e = (localStorage: { k: string }) => localStorage.k;\n",
  "apps/poc/src/storage.ts": "export const storage = () => window.localStorage ?? localStorage;\n",
  "apps/web/src/host/device-storage.ts": "export const storage = () => window.localStorage;\n",
  "apps/web/src/host/z.ts": "export const storage = () => window.localStorage;\n",
  "tests/e2e/h.spec.ts":
    'export { poc } from "@bazhen/poc";\nexport { a } from "../../apps/poc/src/api.ts";\n',
  "tests/support/f.test.ts": 'export { readFileSync } from "node:fs";\n',
  "tests/support/g.medium.test.ts": 'export { readFileSync } from "node:fs";\n',
};

const lines = (...ls: string[]) => ls.map((l) => `${l}\n`).join("");

// The new app's folders, each importing only those below it (docs/app-architecture.md §2, §9),
// one fixture map per rule. An import names a file that isn't there, so no fixture imports another.
const LAYERED: Record<string, string> = {
  "apps/web/src/client/a.ts": lines(
    'export { a } from "../store/z.ts";',
    'export { b } from "./z.ts";',
    'export { c } from "../host/z.ts";',
  ),
  "apps/web/src/store/a.ts": lines(
    'export { a } from "../client/z.ts";',
    'export { b } from "../subjects/z.ts";',
  ),
  "apps/web/src/subjects/a.ts": lines(
    'export { a } from "../store/z.ts";',
    'export { b } from "../client/z.ts";',
    'export { c } from "../shell/z.ts";',
    'export { d } from "../host/z.ts";',
  ),
  "apps/web/src/terminal/a.ts": lines(
    'export { a } from "../client/z.ts";',
    'export { b } from "../subjects/z.ts";',
  ),
  "apps/web/src/terminal/c.ts": lines(
    'export { a } from "../client/terminal-stream.ts";',
    'export { b } from "../client/client.ts";',
  ),
  "apps/web/src/host/a.ts": lines('export { a } from "../store/z.ts";'),
  "apps/web/src/shell/a.ts": lines(
    'export { a } from "../subjects/z.ts";',
    'export { b } from "../screens/z.ts";',
    'export { c } from "../host/z.ts";',
  ),
  "apps/web/src/screens/inbox/a.tsx": lines(
    'export { a } from "../../subjects/z.ts";',
    'export { b } from "../../shell/z.ts";',
    'export { c } from "../../host/z.ts";',
    'export { d } from "../../terminal/z.ts";',
    'export { e } from "../../store/z.ts";',
    'export { f } from "../../client/z.ts";',
  ),
};

const LIBRARIES: Record<string, string> = {
  "apps/web/src/client/b.ts": lines(
    'export { b } from "react";',
    'export { c } from "react/jsx-runtime";',
  ),
  "apps/web/src/store/b.ts": lines('export { c } from "react";'),
  "apps/web/src/subjects/b.ts": lines('export { Terminal } from "@xterm/xterm";'),
  "apps/web/src/terminal/b.ts": lines('export { Terminal } from "@xterm/xterm";'),
};

// The window's size and the desktop app's bridge, read where layout is decided and nowhere else.
const SIZED = lines(
  "export const w = innerWidth;",
  "export const h = window.outerHeight;",
  "export const v = window.visualViewport;",
  "export const b = window.bazhen;",
  'export const m = matchMedia("(max-width: 700px)");',
  'export const r = matchMedia("(prefers-reduced-motion: reduce)");',
  'export { useMediaQuery } from "./media.ts";',
  'export { followViewport } from "@bazhen/web-ui/viewport.ts";',
  'export const a = localStorage.getItem("k");',
);
const SIZE: Record<string, string> = {
  "apps/web/src/screens/b.ts": SIZED,
  "apps/web/src/subjects/c.ts": SIZED,
  "apps/web/src/shell/b.ts": SIZED,
  "apps/web/src/host/b.ts": SIZED,
};

// A folder's own stylesheet, which names nothing, beside an import that does bring a size hook in.
const STYLED: Record<string, string> = {
  "apps/web/src/screens/needs/a.ts": lines(
    'import "./needs.css";',
    'export { useMediaQuery } from "./media.ts";',
  ),
};

// The module that builds the app, imported by the entry and tests alone.
const ENTRY: Record<string, string> = {
  "apps/web/src/main.tsx": lines('export { createApp } from "./app.tsx";'),
  "apps/web/src/other.ts": lines('export { createApp } from "./app.tsx";'),
  "apps/web/src/screens/c.ts": lines('export { createApp } from "../app.tsx";'),
  "apps/web/src/screens/inbox/c.ts": lines('export { createApp } from "../../app.tsx";'),
  "apps/web/src/app.test.ts": lines('export { createApp } from "./app.tsx";'),
};

// A folder's tests keep its bans, as well as a small test's, and may import the app's module.
const TESTS: Record<string, string> = {
  "apps/web/src/client/c.test.ts": lines(
    'export { a } from "../store/z.ts";',
    'export { createApp } from "../app.tsx";',
    'export { readFileSync } from "node:fs";',
  ),
  "apps/web/src/screens/e.medium.test.ts": lines(
    'export { a } from "../store/z.ts";',
    'export { createApp } from "../app.tsx";',
    'export { b } from "../subjects/z.ts";',
  ),
};

const PACKAGES: Record<string, string> = {
  "apps/web/src/d.ts": lines(
    'export { poc } from "@bazhen/poc";',
    'export { a } from "../../poc/src/api.ts";',
  ),
  "packages/web-ui/src/j.ts": lines(
    'export { a } from "@bazhen/web";',
    'export { b } from "../../../apps/web/src/client/a.ts";',
  ),
  "apps/poc/src/k.ts": lines('export { a } from "../../web/src/client/a.ts";'),
};

const WEB_APP_FIXTURES = {
  ...LAYERED,
  ...LIBRARIES,
  ...SIZE,
  ...STYLED,
  ...ENTRY,
  ...TESTS,
  ...PACKAGES,
};

type Diagnostic = {
  code?: string;
  filename?: string;
  labels?: { span?: { line?: number } }[];
};

let dir = "";

beforeEach(() => {
  dir = mkdtempSync(join(tmpdir(), "bz-lint-config-"));
  for (const [file, text] of Object.entries({ ...FIXTURES, ...WEB_APP_FIXTURES })) {
    mkdirSync(dirname(join(dir, file)), { recursive: true });
    writeFileSync(join(dir, file), text);
  }
  // The plugin's path is relative to the config, which moves here.
  const { $schema: _, ...moved } = {
    ...config,
    jsPlugins: [fileURLToPath(new URL("./lint-plugin.ts", import.meta.url))],
  };
  writeFileSync(join(dir, ".oxlintrc.json"), JSON.stringify(moved));
});

afterEach(() => {
  rmSync(dir, { recursive: true, force: true });
});

function diagnostics(files: string[]): Diagnostic[] {
  const out = spawnSync(
    join(repo, "node_modules/.bin/oxlint"),
    ["-c", ".oxlintrc.json", "--format", "json", ...files],
    { cwd: dir, encoding: "utf8" },
  );
  const parsed: { diagnostics: Diagnostic[] } = JSON.parse(out.stdout);
  return parsed.diagnostics;
}

/** Rule codes oxlint reports for each of `fixtures`' files, sorted. */
function ruleHits(fixtures: Record<string, string> = FIXTURES): Record<string, string[]> {
  const hits: Record<string, string[]> = Object.fromEntries(
    Object.keys(fixtures).map((file) => [file, []]),
  );
  for (const d of diagnostics(Object.keys(fixtures))) {
    (hits[d.filename ?? "?"] ??= []).push(d.code ?? "?");
  }
  return Object.fromEntries(Object.entries(hits).map(([file, codes]) => [file, codes.toSorted()]));
}

/** What oxlint reports for each of `fixtures`' files, as `<line> <rule>`, sorted. */
function lineHits(fixtures: Record<string, string>): Record<string, string[]> {
  const hits: Record<string, string[]> = Object.fromEntries(
    Object.keys(fixtures).map((file) => [file, []]),
  );
  for (const d of diagnostics(Object.keys(fixtures))) {
    const rule = (d.code ?? "?").replace(/^\w+\((.*)\)$/, "$1");
    (hits[d.filename ?? "?"] ??= []).push(`${d.labels?.[0]?.span?.line ?? "?"} ${rule}`);
  }
  return Object.fromEntries(Object.entries(hits).map(([file, found]) => [file, found.toSorted()]));
}

describe("the generated oxlint config, run by oxlint", () => {
  it("enforces the import matrix and the small-test bans by path", () => {
    expect(ruleHits()).toEqual({
      "packages/protocol/src/a.ts": [
        "eslint(no-restricted-imports)",
        "eslint(no-restricted-imports)",
      ],
      "tests/e2e/b.medium.test.ts": ["eslint(no-restricted-imports)"],
      "packages/protocol/src/c.test.ts": [
        "eslint(no-restricted-imports)",
        "import(no-nodejs-modules)",
      ],
      "apps/poc/src/d.tsx": ["eslint(no-restricted-imports)"],
      "packages/web-ui/src/e.tsx": [],
      // React Aria's UNSTABLE_ exports only in the one module an upgrade looks at.
      "packages/web-ui/src/Menu.tsx": ["eslint(no-restricted-imports)"],
      "packages/web-ui/src/Toast.tsx": [],
      // React Stately, whose toast queue is the same unstable API unprefixed, only in the toast's two.
      "packages/web-ui/src/toasts.ts": [],
      // Widgets load only by a static import, which is all the matrix reads.
      "packages/web-ui/src/Lazy.tsx": ["bazhen(static-import)"],
      "apps/poc/src/g.ts": ["bazhen(static-import)"],
      "packages/web-ui/src/Popover.tsx": ["eslint(no-restricted-imports)"],
      // The design system imports no app, by its name or by a path into it.
      "packages/web-ui/src/i.ts": [
        "eslint(no-restricted-imports)",
        "eslint(no-restricted-imports)",
      ],
      "packages/web-ui/src/y.ts": ["eslint(no-restricted-globals)"],
      "apps/poc/src/f.ts": ["eslint(no-restricted-imports)"],
      // Storage only through the web app's storage module; a name of the code's own is no use of it.
      "apps/poc/src/z.ts": [
        "eslint(no-restricted-globals)",
        ...Array(3).fill("eslint(no-restricted-properties)"),
      ],
      "apps/poc/src/storage.ts": [],
      "apps/web/src/host/device-storage.ts": [],
      "apps/web/src/host/z.ts": ["eslint(no-restricted-properties)"],
      "tests/e2e/h.spec.ts": ["eslint(no-restricted-imports)", "eslint(no-restricted-imports)"],
      // Playwright's `test` comes only through the module that stops each page's routes.
      "tests/e2e/u.spec.ts": ["eslint(no-restricted-imports)"],
      "tests/e2e/v.ts": ["eslint(no-restricted-imports)"],
      // @playwright/test's default export is its `test`.
      "tests/e2e/w.spec.ts": ["eslint(no-restricted-imports)", "eslint(no-restricted-imports)"],
      "tests/e2e/page-base.ts": [],
      // A spec with a daemon takes `test` from page.ts, whose fixtures close its agents: only the
      // gallery, which starts none, takes the bare one.
      "tests/e2e/bare.spec.ts": ["eslint(no-restricted-imports)"],
      "tests/e2e/support/bare.ts": ["eslint(no-restricted-imports)"],
      "tests/e2e/bare-js.spec.ts": ["eslint(no-restricted-imports)"],
      "tests/e2e/bare-stem.spec.ts": ["eslint(no-restricted-imports)"],
      "tests/e2e/gallery.spec.ts": [],
      // The module built on it takes `test` from it, as every spec with a daemon does from it.
      "tests/e2e/page.ts": ["eslint(no-restricted-imports)"],
      // A small test in tests/support takes no files; a medium one may.
      "tests/support/f.test.ts": ["eslint(no-restricted-imports)"],
      "tests/support/g.medium.test.ts": [],
    });
  });
});

const IMPORT = "no-restricted-imports";

describe("the new app's layers, run by oxlint", () => {
  it("holds each folder to the folders below it", () => {
    expect(lineHits(LAYERED)).toEqual({
      "apps/web/src/client/a.ts": [`1 ${IMPORT}`, `3 ${IMPORT}`],
      "apps/web/src/store/a.ts": [`2 ${IMPORT}`],
      "apps/web/src/subjects/a.ts": [`2 ${IMPORT}`, `3 ${IMPORT}`, `4 ${IMPORT}`],
      "apps/web/src/terminal/a.ts": [`1 ${IMPORT}`, `2 ${IMPORT}`],
      "apps/web/src/terminal/c.ts": [`2 ${IMPORT}`],
      "apps/web/src/host/a.ts": [`1 ${IMPORT}`],
      "apps/web/src/shell/a.ts": [`2 ${IMPORT}`],
      "apps/web/src/screens/inbox/a.tsx": [`5 ${IMPORT}`, `6 ${IMPORT}`],
    });
  });

  it("keeps React out of client/ and xterm in terminal/", () => {
    expect(lineHits(LIBRARIES)).toEqual({
      "apps/web/src/client/b.ts": [`1 ${IMPORT}`, `2 ${IMPORT}`],
      "apps/web/src/store/b.ts": [],
      "apps/web/src/subjects/b.ts": [`1 ${IMPORT}`],
      "apps/web/src/terminal/b.ts": [],
    });
  });

  it("lets only shell/ and host/ read the window's size or reach the bridge", () => {
    const outside = [
      "1 no-restricted-globals",
      "2 no-restricted-properties",
      "3 no-restricted-properties",
      "4 no-restricted-properties",
      "5 size-query",
      `7 ${IMPORT}`,
      `8 ${IMPORT}`,
      "9 no-restricted-globals",
    ];
    expect(lineHits(SIZE)).toEqual({
      "apps/web/src/screens/b.ts": outside,
      "apps/web/src/subjects/c.ts": outside,
      "apps/web/src/shell/b.ts": ["9 no-restricted-globals"],
      "apps/web/src/host/b.ts": ["9 no-restricted-globals"],
    });
  });

  it("lets a screen import its own stylesheet, and still not a size hook", () => {
    expect(lineHits(STYLED)).toEqual({ "apps/web/src/screens/needs/a.ts": [`2 ${IMPORT}`] });
  });

  it("lets only the entry and tests import the module that builds the app", () => {
    expect(lineHits(ENTRY)).toEqual({
      "apps/web/src/main.tsx": [],
      "apps/web/src/other.ts": [`1 ${IMPORT}`],
      "apps/web/src/screens/c.ts": [`1 ${IMPORT}`],
      "apps/web/src/screens/inbox/c.ts": [`1 ${IMPORT}`],
      "apps/web/src/app.test.ts": [],
    });
  });

  it("holds a folder's tests to its bans, as well as to a small test's", () => {
    expect(lineHits(TESTS)).toEqual({
      "apps/web/src/client/c.test.ts": [`1 ${IMPORT}`, "3 no-nodejs-modules", `3 ${IMPORT}`],
      "apps/web/src/screens/e.medium.test.ts": [`1 ${IMPORT}`],
    });
  });

  it("keeps the app and the other web packages out of each other", () => {
    expect(lineHits(PACKAGES)).toEqual({
      "apps/web/src/d.ts": [`1 ${IMPORT}`, `2 ${IMPORT}`],
      "packages/web-ui/src/j.ts": [`1 ${IMPORT}`, `2 ${IMPORT}`],
      "apps/poc/src/k.ts": [`1 ${IMPORT}`],
    });
  });
});

const DEPENDENCY_FIELDS = ["dependencies", "devDependencies", "peerDependencies"] as const;

type Manifest = Partial<Record<(typeof DEPENDENCY_FIELDS)[number], Record<string, string>>>;

/** For each matrix area that has a package.json, the banned packages it declares. */
function bannedDeclarations(): Record<string, string[]> {
  return Object.fromEntries(
    MATRIX.filter((area) => existsSync(join(repo, area.dir, "package.json"))).map((area) => {
      const manifest: Manifest = JSON.parse(
        readFileSync(join(repo, area.dir, "package.json"), "utf8"),
      );
      const declared = DEPENDENCY_FIELDS.flatMap((field) => Object.keys(manifest[field] ?? {}));
      return [area.dir, declared.filter((name) => area.banned.includes(name))];
    }),
  );
}

describe("each package.json, against the import matrix", () => {
  it("declares no workspace package that its area bans", () => {
    expect(bannedDeclarations()).toEqual({
      "packages/protocol": [],
      "apps/poc": [],
      "packages/web-ui": [],
      "apps/web": [],
      "tests/e2e": [],
    });
  });
});
