// Generates .oxlintrc.json from the package import matrix below. Edit the matrix, then run
// `make lint-config`; `make lint` fails when the committed file is stale.
//
// oxlint overrides that match the same file replace each other's `no-restricted-imports`
// instead of merging, so every override repeats its package's full matrix.

import { readFileSync, writeFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { isMain } from "./is-main.ts";

export type Area = {
  dir: string;
  banned: string[];
  /** Packages it may import only these subpath exports of, named without the package. */
  onlySubpaths?: Record<string, string[]>;
  platformFree?: boolean;
  thirdParty?: string[];
  /**
   * Its `*.test.ts` are medium tests, as docs/standards/testing.md sizes the directory, so the
   * small-test bans don't apply to them.
   */
  medium?: boolean;
  /** Libraries it may use only through the wrappers in `via`, which is an area of its own. */
  onlyThrough?: { packages: string[]; via: string };
  /** Libraries its files load only by a static import, the one form this matrix reads. */
  staticOnly?: string[];
  /**
   * Its module that alone imports Playwright's `test`, extending it with the teardown every test
   * needs; its other files take `test` from that module, or from `playwrightTestThrough`.
   */
  playwrightTestIn?: string;
  /**
   * The module its files take `test` from, built on `playwrightTestIn` with what it `adds`; only
   * it and the files named in `bareFor`, which need none of that, may import `playwrightTestIn`.
   */
  playwrightTestThrough?: { module: string; adds: string; bareFor: string[] };
  /**
   * Its one module that may take React Aria's `UNSTABLE_` exports, whose API can change in any
   * release, so an upgrade has one file to look at (docs/standards/ui.md).
   */
  unstableIn?: string;
  /**
   * Its only modules that may import React Stately, whose toast queue is React Aria's unstable toast
   * API under names without the prefix (docs/standards/ui.md).
   */
  stateIn?: string[];
};

const PACKAGE_DIR: Record<string, string> = {
  "@bazhen/protocol": "packages/protocol",
  "@bazhen/poc": "apps/poc",
  "@bazhen/web-ui": "packages/web-ui",
};

const RUNTIME_LIBS = ["ws", "@xterm/*"];
const STATE_LIBS = ["react-stately", "react-stately/*"];
const WIDGET_LIBS = ["react-aria-components", "react-aria-components/*", ...STATE_LIBS];
// The protocol's subpaths the web may import: the zod generated from the Rust protocol, with the
// helpers beside it, and the id its build speaks.
const WEB_PROTOCOL = ["web", "id"];

// tech-stack-and-scaffold.md §3. The single source of the import matrix: docs/standards/code.md
// explains it, and scripts/lint-config.medium.test.ts checks each package.json against it.
export const MATRIX: Area[] = [
  {
    dir: "packages/protocol",
    banned: ["@bazhen/poc", "@bazhen/web-ui"],
    platformFree: true,
    thirdParty: RUNTIME_LIBS,
  },
  // The page against the real daemon: it reaches the daemon over its public surfaces too.
  {
    dir: "tests/e2e",
    playwrightTestIn: "page-base.ts",
    // The gallery starts no daemon (gallery.config.ts), so it has no agents to close.
    playwrightTestThrough: {
      module: "page.ts",
      adds: "its daemon's agents closed",
      bareFor: ["gallery.spec.ts"],
    },
    banned: ["@bazhen/poc", "@bazhen/web-ui"],
  },
  {
    dir: "apps/poc",
    banned: [],
    onlySubpaths: { "@bazhen/protocol": WEB_PROTOCOL },
    platformFree: true,
    thirdParty: ["ws"],
    onlyThrough: { packages: WIDGET_LIBS, via: "packages/web-ui" },
    staticOnly: WIDGET_LIBS,
  },
  // The design system: the one place widgets are wrapped, for every web app, and it imports no app.
  {
    dir: "packages/web-ui",
    banned: ["@bazhen/poc"],
    onlySubpaths: { "@bazhen/protocol": WEB_PROTOCOL },
    platformFree: true,
    thirdParty: RUNTIME_LIBS,
    staticOnly: WIDGET_LIBS,
    unstableIn: "src/Toast.tsx",
    stateIn: ["src/toasts.ts", "src/Toast.tsx"],
  },
  // Repository scripts: Node tools with no package bans, listed so their small tests get the
  // small-test bans.
  { dir: "scripts", banned: [] },
  // The suites' support code: its `*.test.ts` are small and touch no files; one that does is a
  // `*.medium.test.ts`.
  { dir: "tests/support", banned: [] },
];
// Small tests (`*.test.ts`) run in process with no I/O; anything that needs a file, a database or
// a subprocess is a `*.medium.test.ts`.
const SMALL_TEST_BANS = [
  "fs",
  "fs/promises",
  "os",
  "net",
  "http",
  "https",
  "http2",
  "dgram",
  "tls",
  "child_process",
  "worker_threads",
  "sqlite",
].flatMap((m) => [m, `node:${m}`]);

export type Pattern = {
  group: string[];
  message: string;
  importNamePattern?: string;
};
export type Override = {
  files: string[];
  rules: {
    "import/no-nodejs-modules"?: "error";
    "no-restricted-imports"?: Restriction;
    "bazhen/stdio-guard"?: "error" | "off";
    "bazhen/icon-only"?: "error" | "off";
    "bazhen/static-import"?: ["error", { modules: string[] }] | "off";
    "no-restricted-globals"?: ["error", ...{ name: string; message: string }[]] | "off";
    "no-restricted-properties"?: ["error", ...{ property: string; message: string }[]] | "off";
  };
};
type Restriction = ["error", { patterns: Pattern[] }];

const STORAGES = ["localStorage", "sessionStorage"];
/** The one module in the web app that reaches the browser's storage. */
export const DEVICE_STORAGE = "apps/poc/src/storage.ts";

/** The web's source: what the page runs, its app's and its design system's. */
const WEB_SOURCES = ["apps/poc/src", "packages/web-ui/src"];
const STORAGE_MESSAGE =
  `Reach storage only through deviceStorage in ${DEVICE_STORAGE}: with site data blocked, ` +
  "even reading it throws, and a throw while rendering takes the whole page down.";

function packagePatterns(name: string, message: string): Pattern {
  const dir = PACKAGE_DIR[name];
  if (dir === undefined) throw new Error(`unknown package ${name}`);
  const short = dir.split("/")[1] ?? dir;
  return {
    group: [name, `${name}/**`, `**/${dir}/**`, `**/${short}/src/**`],
    message,
  };
}

/** Files an area exempts from one of its bans, as they're the ones it allows that import in. */
type Exempt = {
  extendsPlaywrightTest?: boolean;
  takesBareTest?: boolean;
  takesUnstable?: boolean;
  takesState?: boolean;
};

function restrictions(area: Area, smallTest: boolean, exempt: Exempt = {}): Restriction {
  const where = `${area.dir} (tech-stack-and-scaffold.md §3, docs/standards/code.md)`;
  const patterns: Pattern[] = [
    ...area.banned.map((p) => packagePatterns(p, `${where} must not import ${p}.`)),
    ...Object.entries(area.onlySubpaths ?? {}).map(([p, allowed]) => {
      const pattern = packagePatterns(
        p,
        `${where} may import from ${p} only ${allowed.map((a) => `${p}/${a}`).join(", ")}.`,
      );
      return { ...pattern, group: [...pattern.group, ...allowed.map((a) => `!${p}/${a}`)] };
    }),
  ];
  if (area.playwrightTestIn !== undefined && exempt.extendsPlaywrightTest !== true) {
    patterns.push({
      group: ["@playwright/test"],
      importNamePattern: "^(?:test|default)$",
      message:
        `${where} takes \`test\` from ${area.dir}/${area.playwrightTestIn}, whose page stops its ` +
        "routes before the test's context closes" +
        (area.playwrightTestThrough === undefined
          ? "."
          : `, or with ${area.playwrightTestThrough.adds} from ${area.dir}/${area.playwrightTestThrough.module}.`),
    });
  }
  const through = area.playwrightTestThrough;
  if (through !== undefined && exempt.takesBareTest !== true) {
    patterns.push({
      // Each way an import can spell the module; a dynamic import() is review's to catch.
      group: [".ts", ".js", ""].flatMap((ext) => {
        const name = `${area.playwrightTestIn?.replace(/\.ts$/, "") ?? ""}${ext}`;
        return [`./${name}`, `**/${name}`];
      }),
      message:
        `${where} takes \`test\` from ${area.dir}/${through.module}, with ${through.adds}: ` +
        `only ${through.bareFor.map((f) => `${area.dir}/${f}`).join(", ")}, which start no daemon, ` +
        `take ${area.dir}/${area.playwrightTestIn}.`,
    });
  }
  if (area.unstableIn !== undefined && exempt.takesUnstable !== true) {
    patterns.push({
      group: WIDGET_LIBS.filter((lib) => !STATE_LIBS.includes(lib)),
      importNamePattern: "^UNSTABLE_",
      message:
        `${where} takes React Aria's UNSTABLE_ exports only in ${area.dir}/${area.unstableIn}, ` +
        "so an upgrade that changes them has one file to look at (docs/standards/ui.md).",
    });
  }
  if (area.stateIn !== undefined && exempt.takesState !== true) {
    patterns.push({
      group: STATE_LIBS,
      message:
        `${where} takes React Stately only in ${area.stateIn.map((f) => `${area.dir}/${f}`).join(", ")}: ` +
        "its toast queue is React Aria's unstable toast API without the prefix (docs/standards/ui.md).",
    });
  }
  if (area.thirdParty?.length) {
    patterns.push({
      group: area.thirdParty,
      message: `${where} must not import runtime libraries.`,
    });
  }
  if (area.onlyThrough !== undefined) {
    patterns.push({
      group: area.onlyThrough.packages,
      message: `${where} takes widgets from the wrappers in ${area.onlyThrough.via} (docs/standards/ui.md).`,
    });
  }
  if (smallTest) {
    patterns.push({
      group: SMALL_TEST_BANS,
      message:
        "A *.test.ts is a small test: no files, sockets, processes or databases. Rename it *.medium.test.ts (docs/standards/testing.md).",
    });
  }
  return ["error", { patterns }];
}

function overrides(): Override[] {
  const areas = MATRIX.flatMap((area): Override[] => {
    const base = area.platformFree ? { "import/no-nodejs-modules": "error" as const } : {};
    return [
      {
        files: [`${area.dir}/**/*.ts`, `${area.dir}/**/*.tsx`],
        rules: {
          ...base,
          "no-restricted-imports": restrictions(area, false),
        },
      },
      ...(area.playwrightTestIn === undefined
        ? []
        : [
            {
              files: [`${area.dir}/${area.playwrightTestIn}`],
              rules: {
                ...base,
                "no-restricted-imports": restrictions(area, false, {
                  extendsPlaywrightTest: true,
                  takesBareTest: true,
                }),
              },
            },
          ]),
      // One override for each file an exemption names, with all of that file's exemptions: a later
      // override for the same file would replace the rule, not add to it.
      ...[
        ...new Set([
          ...(area.unstableIn === undefined ? [] : [area.unstableIn]),
          ...(area.stateIn ?? []),
        ]),
      ].map((file) => ({
        files: [`${area.dir}/${file}`],
        rules: {
          ...base,
          "no-restricted-imports": restrictions(area, false, {
            takesUnstable: file === area.unstableIn,
            takesState: area.stateIn?.includes(file) === true,
          }),
        },
      })),
      ...(area.playwrightTestThrough === undefined
        ? []
        : [
            {
              files: [area.playwrightTestThrough.module, ...area.playwrightTestThrough.bareFor].map(
                (f) => `${area.dir}/${f}`,
              ),
              rules: {
                ...base,
                "no-restricted-imports": restrictions(area, false, { takesBareTest: true }),
              },
            },
          ]),
      {
        files: [`${area.dir}/**/*.test.ts`, `${area.dir}/**/*.test.tsx`],
        rules: {
          ...base,
          "no-restricted-imports": restrictions(area, area.medium !== true),
        },
      },
      {
        files: [`${area.dir}/**/*.medium.test.ts`],
        rules: {
          ...base,
          "no-restricted-imports": restrictions(area, false),
        },
      },
      ...(area.staticOnly === undefined
        ? []
        : [
            {
              files: [`${area.dir}/**/*.ts`, `${area.dir}/**/*.tsx`],
              rules: {
                "bazhen/static-import": ["error", { modules: area.staticOnly }],
              },
            } satisfies Override,
          ]),
    ];
  });
  return [
    ...areas,
    // Product source only: a test's or a script's child ends with the run it belongs to.
    { files: ["apps/*/src/**", "packages/*/src/**"], rules: { "bazhen/stdio-guard": "error" } },
    {
      files: ["**/*.test.ts", "**/*.test.tsx", "**/testing/**"],
      rules: { "bazhen/stdio-guard": "off" },
    },
    // Icons are drawn in one component: no other code in the web app makes an svg of its own.
    {
      files: WEB_SOURCES.flatMap((dir) => [`${dir}/**/*.ts`, `${dir}/**/*.tsx`]),
      rules: { "bazhen/icon-only": "error" },
    },
    { files: ["packages/web-ui/src/Icon.tsx"], rules: { "bazhen/icon-only": "off" } },
    // Bare, and as a property of anything: window, globalThis, self, or destructured.
    {
      files: WEB_SOURCES.map((dir) => `${dir}/**`),
      rules: {
        "no-restricted-globals": [
          "error",
          ...STORAGES.map((name) => ({ name, message: STORAGE_MESSAGE })),
        ],
        "no-restricted-properties": [
          "error",
          ...STORAGES.map((property) => ({ property, message: STORAGE_MESSAGE })),
        ],
      },
    },
    {
      files: [DEVICE_STORAGE],
      rules: { "no-restricted-globals": "off", "no-restricted-properties": "off" },
    },
  ];
}

export const config = {
  $schema: "./node_modules/oxlint/configuration_schema.json",
  plugins: ["typescript", "unicorn", "import", "react", "react-hooks", "vitest"],
  jsPlugins: ["./scripts/lint-plugin.ts"],
  categories: { correctness: "error", suspicious: "warn" },
  rules: {
    "typescript/no-floating-promises": "error",
    "typescript/no-misused-promises": "error",
    "typescript/no-explicit-any": "error",
    "typescript/switch-exhaustiveness-check": "error",
    "import/no-cycle": "error",
    // A stylesheet is imported only for its effect; any other module must be used.
    "import/no-unassigned-import": ["warn", { allow: ["**/*.css"] }],
    "vitest/no-focused-tests": "error",
    "vitest/no-disabled-tests": "error",
    "vitest/expect-expect": "error",
    "vitest/no-conditional-expect": "error",
    "vitest/no-conditional-in-test": "error",
    "vitest/no-identical-title": "error",
    "vitest/no-standalone-expect": "error",
    "no-console": "off",
    "react/react-in-jsx-scope": "off",
    "bazhen/signal-guard": "error",
    "bazhen/start-guard": "error",
    "bazhen/stdio-guard": "off",
    "bazhen/icon-only": "off",
    "bazhen/static-import": "off",
  },
  overrides: overrides(),
  ignorePatterns: ["dist/**", "**/node_modules/**"],
};

if (isMain(import.meta)) {
  const target = fileURLToPath(new URL("../.oxlintrc.json", import.meta.url));
  const generated = `${JSON.stringify(config, null, 2)}\n`;
  if (process.argv.includes("--check")) {
    if (readFileSync(target, "utf8") !== generated) {
      console.error(".oxlintrc.json is stale: run `make lint-config` and commit the result.");
      process.exit(1);
    }
  } else {
    writeFileSync(target, generated);
  }
}
