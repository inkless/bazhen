// Runs the generated .oxlintrc.json through the real oxlint on fixture files laid out like the
// repository, so the import matrix is checked as oxlint applies it, not just as JSON. Then checks
// that no package.json declares a workspace package its area bans: pnpm lets a package import
// what it declares, so a banned dependency there would contradict the matrix.

import { spawnSync } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { MATRIX } from "./lint-config.ts";

const repo = fileURLToPath(new URL("..", import.meta.url));

const FIXTURES: Record<string, string> = {
  "packages/protocol/src/a.ts":
    'export { a } from "../../../apps/web/src/api.ts";\n' +
    'export { b } from "../../web/src/api.ts";\n',
  "tests/e2e/b.medium.test.ts":
    'export { readFileSync } from "node:fs";\nexport { web } from "@bazhen/web";\n',
  "packages/protocol/src/c.test.ts": 'export { readFileSync } from "node:fs";\n',
  "apps/web/src/d.tsx": 'export { Button } from "react-aria-components";\n',
  "packages/web-ui/src/e.tsx": 'export { Button } from "react-aria-components";\n',
  "packages/web-ui/src/Menu.tsx":
    'export { UNSTABLE_Toast as Toast } from "react-aria-components";\n',
  "packages/web-ui/src/Toast.tsx":
    'export { UNSTABLE_Toast } from "react-aria-components";\n' +
    'export type { ToastQueue } from "react-stately";\n',
  "packages/web-ui/src/toasts.ts": 'export { ToastQueue } from "react-stately";\n',
  "packages/web-ui/src/Lazy.tsx":
    'export const toast = import("react-aria-components").then((m) => m.UNSTABLE_Toast);\n',
  "apps/web/src/g.ts": "export const queue = import(`react-stately`);\n",
  "packages/web-ui/src/Popover.tsx": 'export { ToastQueue } from "react-stately";\n',
  "packages/web-ui/src/i.ts":
    'export { a } from "../../../apps/web/src/api.ts";\nexport { web } from "@bazhen/web";\n',
  "packages/web-ui/src/y.ts": 'export const a = localStorage.getItem("k");\n',
  "apps/web/src/f.ts": 'export { ToastQueue } from "react-stately";\n',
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
  "apps/web/src/z.ts":
    'export const a = localStorage.getItem("k");\n' +
    "export const b = window.sessionStorage;\n" +
    'export const c = globalThis["localStorage"];\n' +
    "export const { localStorage: d } = window;\n" +
    "export const e = (localStorage: { k: string }) => localStorage.k;\n",
  "apps/web/src/storage.ts": "export const storage = () => window.localStorage ?? localStorage;\n",
  "tests/e2e/h.spec.ts":
    'export { web } from "@bazhen/web";\nexport { a } from "../../apps/web/src/api.ts";\n',
  "tests/support/f.test.ts": 'export { readFileSync } from "node:fs";\n',
  "tests/support/g.medium.test.ts": 'export { readFileSync } from "node:fs";\n',
};

type Diagnostic = { code?: string; filename?: string };

let dir = "";

beforeEach(() => {
  dir = mkdtempSync(join(tmpdir(), "bz-lint-config-"));
  for (const [file, text] of Object.entries(FIXTURES)) {
    mkdirSync(dirname(join(dir, file)), { recursive: true });
    writeFileSync(join(dir, file), text);
  }
  const config: Record<string, unknown> = JSON.parse(
    readFileSync(join(repo, ".oxlintrc.json"), "utf8"),
  );
  delete config["$schema"];
  // A plugin path is relative to the config, which moves here.
  const plugins = config["jsPlugins"];
  if (Array.isArray(plugins)) config["jsPlugins"] = plugins.map((p) => join(repo, String(p)));
  writeFileSync(join(dir, ".oxlintrc.json"), JSON.stringify(config));
});

afterEach(() => {
  rmSync(dir, { recursive: true, force: true });
});

/** Rule codes oxlint reports for each fixture file, sorted. */
function ruleHits(): Record<string, string[]> {
  const out = spawnSync(
    join(repo, "node_modules/.bin/oxlint"),
    ["-c", ".oxlintrc.json", "--format", "json", ...Object.keys(FIXTURES)],
    { cwd: dir, encoding: "utf8" },
  );
  const parsed: { diagnostics: Diagnostic[] } = JSON.parse(out.stdout);
  const hits: Record<string, string[]> = Object.fromEntries(
    Object.keys(FIXTURES).map((file) => [file, []]),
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
      "apps/web/src/d.tsx": ["eslint(no-restricted-imports)"],
      "packages/web-ui/src/e.tsx": [],
      // React Aria's UNSTABLE_ exports only in the one module an upgrade looks at.
      "packages/web-ui/src/Menu.tsx": ["eslint(no-restricted-imports)"],
      "packages/web-ui/src/Toast.tsx": [],
      // React Stately, whose toast queue is the same unstable API unprefixed, only in the toast's two.
      "packages/web-ui/src/toasts.ts": [],
      // Widgets load only by a static import, which is all the matrix reads.
      "packages/web-ui/src/Lazy.tsx": ["bazhen(static-import)"],
      "apps/web/src/g.ts": ["bazhen(static-import)"],
      "packages/web-ui/src/Popover.tsx": ["eslint(no-restricted-imports)"],
      // The design system imports no app, by its name or by a path into it.
      "packages/web-ui/src/i.ts": [
        "eslint(no-restricted-imports)",
        "eslint(no-restricted-imports)",
      ],
      "packages/web-ui/src/y.ts": ["eslint(no-restricted-globals)"],
      "apps/web/src/f.ts": ["eslint(no-restricted-imports)"],
      // Storage only through the web app's storage module; a name of the code's own is no use of it.
      "apps/web/src/z.ts": [
        "eslint(no-restricted-globals)",
        ...Array(3).fill("eslint(no-restricted-properties)"),
      ],
      "apps/web/src/storage.ts": [],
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
      "apps/web": [],
      "packages/web-ui": [],
      "tests/e2e": [],
    });
  });
});
