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
  "tests/e2e/h.spec.ts":
    'export { poc } from "@bazhen/poc";\nexport { a } from "../../apps/poc/src/api.ts";\n',
  "tests/support/f.test.ts": 'export { readFileSync } from "node:fs";\n',
  "tests/support/g.medium.test.ts": 'export { readFileSync } from "node:fs";\n',
};

// The new app's folders, each importing only those below it (docs/app-architecture.md §2, §9).
const WEB_APP_FIXTURES: Record<string, string> = {
  "apps/web/src/client/a.ts":
    'export { a } from "../store/z.ts";\nexport { b } from "react";\nexport { c } from "./c.ts";\n',
  "apps/web/src/store/a.ts":
    'export { a } from "../client/z.ts";\nexport { b } from "../subjects/z.ts";\n' +
    'export { c } from "react";\n',
  "apps/web/src/subjects/a.ts":
    'export { a } from "../store/z.ts";\nexport { b } from "../client/z.ts";\n' +
    'export { c } from "../shell/z.ts";\nexport { d } from "../host/z.ts";\n',
  "apps/web/src/subjects/b.ts": 'export { Terminal } from "@xterm/xterm";\n',
  "apps/web/src/terminal/a.ts":
    'export { Terminal } from "@xterm/xterm";\nexport { a } from "../client/z.ts";\n' +
    'export { b } from "../subjects/z.ts";\n',
  "apps/web/src/shell/a.ts":
    'export { a } from "../subjects/z.ts";\nexport { b } from "../screens/z.ts";\n',
  "apps/web/src/screens/inbox/a.tsx":
    'export { a } from "../../subjects/z.ts";\nexport { b } from "../../shell/z.ts";\n' +
    'export { c } from "../../host/z.ts";\nexport { d } from "../../terminal/z.ts";\n' +
    'export { e } from "../../store/z.ts";\nexport { f } from "../../client/z.ts";\n',
  // The window's size and the desktop app's bridge, read where layout is decided and nowhere else.
  "apps/web/src/screens/b.ts":
    "export const w = innerWidth;\nexport const h = window.outerHeight;\n" +
    "export const b = window.bazhen;\n" +
    'export const m = matchMedia("(max-width: 700px)");\n' +
    'export const r = matchMedia("(prefers-reduced-motion: reduce)");\n' +
    'export { useMediaQuery } from "./media.ts";\n',
  "apps/web/src/shell/b.ts":
    "export const w = innerWidth;\nexport const h = window.outerHeight;\n" +
    'export const m = matchMedia("(max-width: 700px)");\n' +
    'export { useMediaQuery } from "./media.ts";\n',
  "apps/web/src/host/a.ts": 'export const b = window.bazhen;\nexport { a } from "../store/z.ts";\n',
  "apps/web/src/shell/c.ts": 'export const a = localStorage.getItem("k");\n',
  // The module that builds the app, imported by the entry and tests alone.
  "apps/web/src/main.tsx": 'export { createApp } from "./app.tsx";\n',
  "apps/web/src/other.ts": 'export { createApp } from "./app.tsx";\n',
  "apps/web/src/screens/c.ts": 'export { createApp } from "../app.tsx";\n',
  "apps/web/src/screens/inbox/c.ts": 'export { createApp } from "../../app.tsx";\n',
  "apps/web/src/app.test.ts": 'export { createApp } from "./app.tsx";\n',
  // A test is held to its folder's bans, as well as to a small test's.
  "apps/web/src/client/c.test.ts":
    'export { a } from "../store/z.ts";\nexport { createApp } from "../app.tsx";\n' +
    'export { readFileSync } from "node:fs";\n',
  "apps/web/src/d.ts":
    'export { poc } from "@bazhen/poc";\nexport { a } from "../../poc/src/api.ts";\n',
  "packages/web-ui/src/j.ts":
    'export { a } from "@bazhen/web";\nexport { b } from "../../../apps/web/src/client/a.ts";\n',
  "apps/poc/src/k.ts": 'export { a } from "../../web/src/client/a.ts";\n',
};

type Diagnostic = { code?: string; filename?: string };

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

/** Rule codes oxlint reports for each of `fixtures`' files, sorted. */
function ruleHits(fixtures: Record<string, string> = FIXTURES): Record<string, string[]> {
  const out = spawnSync(
    join(repo, "node_modules/.bin/oxlint"),
    ["-c", ".oxlintrc.json", "--format", "json", ...Object.keys(fixtures)],
    { cwd: dir, encoding: "utf8" },
  );
  const parsed: { diagnostics: Diagnostic[] } = JSON.parse(out.stdout);
  const hits: Record<string, string[]> = Object.fromEntries(
    Object.keys(fixtures).map((file) => [file, []]),
  );
  for (const d of parsed.diagnostics) (hits[d.filename ?? "?"] ??= []).push(d.code ?? "?");
  return Object.fromEntries(Object.entries(hits).map(([file, codes]) => [file, codes.toSorted()]));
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

const IMPORT = "eslint(no-restricted-imports)";

describe("the new app's layers, run by oxlint", () => {
  it("holds each folder to the folders below it, xterm to terminal, the size to shell and host, and the app's root to the entry", () => {
    expect(ruleHits(WEB_APP_FIXTURES)).toEqual({
      "apps/web/src/client/a.ts": [IMPORT, IMPORT],
      "apps/web/src/store/a.ts": [IMPORT],
      "apps/web/src/subjects/a.ts": [IMPORT, IMPORT, IMPORT],
      "apps/web/src/subjects/b.ts": [IMPORT],
      "apps/web/src/terminal/a.ts": [IMPORT],
      "apps/web/src/shell/a.ts": [IMPORT],
      "apps/web/src/screens/inbox/a.tsx": [IMPORT, IMPORT],
      "apps/web/src/screens/b.ts": [
        "bazhen(size-query)",
        "eslint(no-restricted-globals)",
        IMPORT,
        "eslint(no-restricted-properties)",
        "eslint(no-restricted-properties)",
      ],
      "apps/web/src/shell/b.ts": [],
      "apps/web/src/host/a.ts": [IMPORT],
      "apps/web/src/shell/c.ts": ["eslint(no-restricted-globals)"],
      "apps/web/src/main.tsx": [],
      "apps/web/src/other.ts": [IMPORT],
      "apps/web/src/screens/c.ts": [IMPORT],
      "apps/web/src/screens/inbox/c.ts": [IMPORT],
      "apps/web/src/app.test.ts": [],
      "apps/web/src/client/c.test.ts": [IMPORT, IMPORT, "import(no-nodejs-modules)"],
      "apps/web/src/d.ts": [IMPORT, IMPORT],
      "packages/web-ui/src/j.ts": [IMPORT, IMPORT],
      "apps/poc/src/k.ts": [IMPORT],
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
