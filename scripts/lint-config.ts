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
   * Its one module that may take React Aria's `UNSAFE_` exports, which reach past its components'
   * guarantees, so an upgrade has one file to look at.
   */
  unsafeIn?: string;
  /**
   * Its only modules that may import React Stately, whose toast queue is React Aria's unstable toast
   * API under names without the prefix (docs/standards/ui.md).
   */
  stateIn?: string[];
  /** Its `src/` folders, each held to importing only the folders below it. */
  layers?: Layer[];
  /** Libraries only the files of these `layers` may import. */
  onlyInLayers?: { packages: string[]; layers: string[] }[];
  /** The `layers` that alone may read the window's size or reach the desktop app's bridge. */
  sizeQueriesIn?: string[];
  /** Its module that builds the app, which only `importedBy` and tests may import. */
  entry?: { module: string; importedBy: string[] };
};

/**
 * A folder of an area's `src/`: which of the area's other folders and which libraries it may not
 * import, the one module it may import of a folder it may not import the rest of, and whether it
 * holds only `.ts`, so no JSX brings in React's runtime.
 */
export type Layer = {
  folder: string;
  notFrom: string[];
  onlyModule?: { of: string; module: string };
  notLibs?: string[];
  tsOnly?: boolean;
};

const PACKAGE_DIR: Record<string, string> = {
  "@bazhen/protocol": "packages/protocol",
  "@bazhen/web": "apps/web",
  "@bazhen/web-ui": "packages/web-ui",
};

const RUNTIME_LIBS = ["ws", "@xterm/*"];
const STATE_LIBS = ["react-stately", "react-stately/*"];
// React Aria's hooks, for what its components don't wrap (a landmark, the overlays' portal), are
// a widget library like its components: web-ui alone takes them.
const WIDGET_LIBS = [
  "react-aria-components",
  "react-aria-components/*",
  "react-aria",
  "react-aria/*",
  ...STATE_LIBS,
];
// The protocol's subpaths the web may import: the zod generated from the Rust protocol, with the
// helpers beside it, and the id its build speaks.
const WEB_PROTOCOL = ["web", "id"];
const REACT = ["react", "react/*", "react-dom", "react-dom/*"];

// The dev-only folders beside the app's layers, which no layer imports: the gallery's page, and
// the modules vite.config.ts imports.
const DEV_ONLY = ["gallery", "dev"];
const APP_LAYERS = ["client", "host", "store", "subjects", "terminal", "shell", "screens"];

// docs/app-architecture.md §2 and §9, lowest first: each folder imports only those below it.
// client/ is reached only through store/ and terminal/, and store/ only through subjects/.
const WEB_LAYERS: Layer[] = [
  {
    folder: "client",
    notFrom: ["host", "store", "subjects", "terminal", "shell", "screens", ...DEV_ONLY],
    notLibs: REACT,
    tsOnly: true,
  },
  {
    folder: "host",
    notFrom: ["client", "store", "subjects", "terminal", "shell", "screens", ...DEV_ONLY],
  },
  { folder: "store", notFrom: ["host", "subjects", "terminal", "shell", "screens", ...DEV_ONLY] },
  {
    folder: "terminal",
    notFrom: ["host", "store", "subjects", "shell", "screens", ...DEV_ONLY],
    onlyModule: { of: "client", module: "terminal-stream.ts" },
  },
  { folder: "subjects", notFrom: ["client", "host", "terminal", "shell", "screens", ...DEV_ONLY] },
  { folder: "shell", notFrom: ["client", "store", "screens", ...DEV_ONLY] },
  { folder: "screens", notFrom: ["client", "store", ...DEV_ONLY] },
  // Its stories come by glob, not import, so it draws whatever has one and imports no layer.
  { folder: "gallery", notFrom: [...APP_LAYERS, "dev"] },
  { folder: "dev", notFrom: [...APP_LAYERS, "gallery"], notLibs: REACT, tsOnly: true },
];

// tech-stack-and-scaffold.md §3. The single source of the import matrix: docs/standards/code.md
// explains it, and scripts/lint-config.medium.test.ts checks each package.json against it.
export const MATRIX: Area[] = [
  {
    dir: "packages/protocol",
    banned: ["@bazhen/web", "@bazhen/web-ui"],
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
    banned: ["@bazhen/web", "@bazhen/web-ui"],
  },
  // The desktop window: it shows the daemon's page and shares no code with it.
  { dir: "apps/electron", banned: ["@bazhen/web", "@bazhen/web-ui", "@bazhen/protocol"] },
  {
    dir: "tests/desktop",
    playwrightTestIn: "desktop.ts",
    banned: ["@bazhen/web", "@bazhen/web-ui"],
  },
  // The design system: the one place widgets are wrapped, for any web app, and it imports none.
  {
    dir: "packages/web-ui",
    banned: ["@bazhen/web"],
    onlySubpaths: { "@bazhen/protocol": WEB_PROTOCOL },
    platformFree: true,
    thirdParty: RUNTIME_LIBS,
    staticOnly: WIDGET_LIBS,
    unstableIn: "src/Toast.tsx",
    unsafeIn: "src/OverlayRoot.tsx",
    stateIn: ["src/toasts.ts", "src/Toast.tsx"],
  },
  // The app (docs/app-architecture.md), in layers.
  {
    dir: "apps/web",
    banned: [],
    onlySubpaths: { "@bazhen/protocol": WEB_PROTOCOL },
    platformFree: true,
    thirdParty: ["ws"],
    onlyThrough: { packages: WIDGET_LIBS, via: "packages/web-ui" },
    staticOnly: WIDGET_LIBS,
    layers: WEB_LAYERS,
    onlyInLayers: [{ packages: ["@xterm/*"], layers: ["terminal"] }],
    sizeQueriesIn: ["shell", "host"],
    entry: { module: "src/app.tsx", importedBy: ["src/main.tsx"] },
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
    "bazhen/size-query"?: "error" | "off";
    "bazhen/static-import"?: ["error", { modules: string[] }] | "off";
    "no-restricted-globals"?: ["error", ...{ name: string; message: string }[]] | "off";
    "no-restricted-properties"?: ["error", ...{ property: string; message: string }[]] | "off";
  };
};
type Restriction = ["error", { patterns: Pattern[] }];

const STORAGES = ["localStorage", "sessionStorage"];
/** The one module of the web that reaches the browser's storage. */
export const DEVICE_STORAGE = "apps/web/src/host/device-storage.ts";
/**
 * The two product modules that start an async child process. Each hears every stream's error.
 * The first runs the person's own ssh, which holds the desktop app's line to another computer for as
 * long as it stands.
 */
export const RUNS_SSH = "apps/electron/src/remote/ssh.ts";
/**
 * The second has `bazhen` start Bazhen. A start takes up to two minutes and more, as a login shell
 * is asked and a large store opened, and the app's windows stand still while main waits for a child.
 */
export const RUNS_BAZHEN = "apps/electron/src/starting.ts";

/** The web's source: what the page runs, its app's and its design system's. */
const WEB_SOURCES = ["apps/web/src", "packages/web-ui/src"];
const STORAGE_WHY =
  "with site data blocked, even reading it throws, and a throw while rendering takes the whole page down.";
const STORAGE_MESSAGE = `Reach storage only through the host's storage, which ${DEVICE_STORAGE} makes: ${STORAGE_WHY}`;

/** The window's size, and the desktop app's bridge, as globals and as properties of anything. */
const SIZE_GLOBALS = [
  "innerWidth",
  "innerHeight",
  "outerWidth",
  "outerHeight",
  "visualViewport",
  "bazhen",
];
/** The design system's module that follows the viewport's size. */
const SIZE_MODULES = ["@bazhen/web-ui/viewport", "@bazhen/web-ui/viewport.*"];
const SIZE_MESSAGE =
  "Only shell/ and host/ read the window's size or reach the desktop app's bridge " +
  "(window.bazhen): the shell picks what shows at each size, through packages/web-ui's " +
  "viewport.ts, a screen gets the space it is given, and the rest ask the host through useHost() " +
  "(docs/app-architecture.md §5, §7, §9).";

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
  takesUnsafe?: boolean;
  takesState?: boolean;
  takesEntry?: boolean;
};

/** Each way an import from another of an area's files can spell `module`, which is in its `src/`. */
const spellings = (module: string) => {
  const stem = module.replace(/^src\//, "").replace(/\.tsx?$/, "");
  return [".tsx", ".ts", ".js", ""].flatMap((ext) => [
    `./${stem}${ext}`,
    `../${stem}${ext}`,
    ...(ext === "" ? [] : [`**/${stem}${ext}`]),
  ]);
};

function restrictions(
  area: Area,
  smallTest: boolean,
  exempt: Exempt = {},
  layer?: Layer,
): Restriction {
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
  if (area.unsafeIn !== undefined && exempt.takesUnsafe !== true) {
    patterns.push({
      group: WIDGET_LIBS.filter((lib) => !STATE_LIBS.includes(lib)),
      importNamePattern: "^UNSAFE_",
      message:
        `${where} takes React Aria's UNSAFE_ exports only in ${area.dir}/${area.unsafeIn}, ` +
        "so an upgrade that changes them has one file to look at.",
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
  if (area.entry !== undefined && exempt.takesEntry !== true) {
    patterns.push({
      group: spellings(area.entry.module),
      message:
        `${where}: only ${area.entry.importedBy.map((f) => `${area.dir}/${f}`).join(", ")} and ` +
        `tests import ${area.dir}/${area.entry.module}, which builds the app; the rest take what ` +
        "it builds from their layer's hooks (docs/app-architecture.md §2).",
    });
  }
  for (const only of area.onlyInLayers ?? []) {
    if (layer !== undefined && only.layers.includes(layer.folder)) continue;
    patterns.push({
      group: only.packages,
      message: `${where} takes ${only.packages.join(", ")} only in ${only.layers.map((l) => `${area.dir}/src/${l}/`).join(", ")} (docs/app-architecture.md §9).`,
    });
  }
  if (
    area.sizeQueriesIn !== undefined &&
    (layer === undefined || !area.sizeQueriesIn.includes(layer.folder))
  ) {
    patterns.push(
      // A stylesheet's import names nothing, so it can't bring `useMediaQuery` in.
      { group: ["**", "!**/*.css"], importNamePattern: "^useMediaQuery$", message: SIZE_MESSAGE },
      { group: SIZE_MODULES, message: SIZE_MESSAGE },
    );
  }
  if (layer !== undefined) {
    const here = `${area.dir}/src/${layer.folder}/`;
    patterns.push(
      ...layer.notFrom.map((folder) => ({
        group: [`**/${folder}/**`],
        message: `${here} may not import ${area.dir}/src/${folder}/: a folder imports only those below it (docs/app-architecture.md §2, §9).`,
      })),
    );
    if (layer.onlyModule !== undefined) {
      const { of, module } = layer.onlyModule;
      patterns.push({
        group: [`**/${of}/**`, `!**/${of}/${module}`],
        message: `${here} imports only ${module} of ${area.dir}/src/${of}/ (docs/app-architecture.md §2, §9).`,
      });
    }
    if (layer.notLibs?.length) {
      patterns.push({
        group: layer.notLibs,
        message: `${here} may not import ${layer.notLibs.join(", ")} (docs/app-architecture.md §9).`,
      });
    }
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

/** The overrides of an area's tests, or of one folder's: small, then medium. Tests may take the entry. */
function testOverrides(area: Area, base: Override["rules"], layer?: Layer): Override[] {
  const under = layer === undefined ? area.dir : `${area.dir}/src/${layer.folder}`;
  return [
    {
      files: [`${under}/**/*.test.ts`, `${under}/**/*.test.tsx`],
      rules: {
        ...base,
        "no-restricted-imports": restrictions(
          area,
          area.medium !== true,
          { takesEntry: true },
          layer,
        ),
      },
    },
    {
      files: [`${under}/**/*.medium.test.ts`],
      rules: {
        ...base,
        "no-restricted-imports": restrictions(area, false, { takesEntry: true }, layer),
      },
    },
  ];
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
      ...(area.entry === undefined
        ? []
        : [
            {
              files: area.entry.importedBy.map((f) => `${area.dir}/${f}`),
              rules: {
                ...base,
                "no-restricted-imports": restrictions(area, false, { takesEntry: true }),
              },
            },
          ]),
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
          ...(area.unsafeIn === undefined ? [] : [area.unsafeIn]),
          ...(area.stateIn ?? []),
        ]),
      ].map((file) => ({
        files: [`${area.dir}/${file}`],
        rules: {
          ...base,
          "no-restricted-imports": restrictions(area, false, {
            takesUnstable: file === area.unstableIn,
            takesUnsafe: file === area.unsafeIn,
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
      ...testOverrides(area, base),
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
      // A folder's files after the area's, so its rule replaces the area's for them; its tests'
      // after its own, for the same reason.
      ...(area.layers ?? []).flatMap((layer): Override[] => [
        {
          files: [
            `${area.dir}/src/${layer.folder}/**/*.ts`,
            `${area.dir}/src/${layer.folder}/**/*.tsx`,
          ],
          rules: { ...base, "no-restricted-imports": restrictions(area, false, {}, layer) },
        },
        ...testOverrides(area, base, layer),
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
    { files: [RUNS_SSH, RUNS_BAZHEN], rules: { "bazhen/stdio-guard": "off" } },
    // Icons are drawn in one component: no other code in the web app makes an svg of its own.
    {
      files: WEB_SOURCES.flatMap((dir) => [`${dir}/**/*.ts`, `${dir}/**/*.tsx`]),
      rules: { "bazhen/icon-only": "error" },
    },
    { files: ["packages/web-ui/src/Icon.tsx"], rules: { "bazhen/icon-only": "off" } },
    // Bare, and as a property of anything: window, globalThis, self, or destructured. A folder that
    // may read the size comes after its app, as one override replaces another's list.
    ...WEB_SOURCES.flatMap((dir): Override[] => {
      const area = MATRIX.find((a) => dir.startsWith(`${a.dir}/`));
      const readers = area?.sizeQueriesIn ?? [];
      return [
        { files: [`${dir}/**`], rules: globalBans(area?.sizeQueriesIn !== undefined) },
        ...(readers.length === 0
          ? []
          : [{ files: readers.map((f) => `${dir}/${f}/**`), rules: globalBans(false) }]),
      ];
    }),
    {
      files: [DEVICE_STORAGE],
      rules: { "no-restricted-globals": "off", "no-restricted-properties": "off" },
    },
    // The window's size only where the app decides layout; the files that may read it come after.
    ...MATRIX.flatMap((area): Override[] =>
      area.sizeQueriesIn === undefined
        ? []
        : [
            { files: [`${area.dir}/src/**`], rules: { "bazhen/size-query": "error" } },
            {
              files: area.sizeQueriesIn.map((f) => `${area.dir}/src/${f}/**`),
              rules: { "bazhen/size-query": "off" },
            },
          ],
    ),
  ];
}

/** The storage bans, with the size and bridge bans when `sized`. */
function globalBans(sized: boolean): Override["rules"] {
  const names = [
    ...STORAGES.map((name) => ({ name, message: STORAGE_MESSAGE })),
    ...(sized ? SIZE_GLOBALS.map((name) => ({ name, message: SIZE_MESSAGE })) : []),
  ];
  return {
    "no-restricted-globals": ["error", ...names],
    "no-restricted-properties": [
      "error",
      ...names.map(({ name, message: why }) => ({ property: name, message: why })),
    ],
  };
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
    "bazhen/size-query": "off",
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
