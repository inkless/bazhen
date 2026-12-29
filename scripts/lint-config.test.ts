import { describe, expect, it } from "vitest";
import { config, DEVICE_STORAGE } from "./lint-config.ts";

const overrideFor = (glob: string) => {
  const found = config.overrides.find((o) => o.files[0] === glob);
  if (found === undefined) throw new Error(`no override for ${glob}`);
  return found;
};

const patterns = (glob: string) => {
  const rule = overrideFor(glob).rules["no-restricted-imports"];
  if (rule === undefined) throw new Error(`no import restrictions for ${glob}`);
  return rule[1].patterns;
};

/** The modules a glob's files may import nothing from, leaving out bans on some names only. */
const banned = (glob: string) =>
  patterns(glob)
    .filter((p) => p.importNamePattern === undefined)
    .flatMap((p) => p.group);

/** Whether a glob's files may import React Stately. */
const takesState = (glob: string) => !banned(glob).includes("react-stately");

describe("generated oxlint config", () => {
  it("bans every form of a web import from packages/protocol, and no package the workspace lacks", () => {
    const protocol = banned("packages/protocol/**/*.ts");
    expect([
      protocol.filter((group) => /^@bazhen\/[^/*]+$/.test(group)),
      protocol.filter((group) => /web/.test(group)),
    ]).toEqual([
      ["@bazhen/web", "@bazhen/web-ui"],
      [
        "@bazhen/web",
        "@bazhen/web/**",
        "**/apps/web/**",
        "**/web/src/**",
        "@bazhen/web-ui",
        "@bazhen/web-ui/**",
        "**/packages/web-ui/**",
        "**/web-ui/src/**",
      ],
    ]);
  });

  it("lets apps/web take React Aria only through the wrappers in packages/web-ui", () => {
    expect([
      banned("apps/web/**/*.ts").includes("react-aria-components"),
      banned("packages/web-ui/**/*.ts").includes("react-aria-components"),
      banned("packages/web-ui/**/*.ts").includes("**/packages/protocol/**"),
    ]).toEqual([true, false, true]);
  });

  it("keeps packages/web-ui from importing the web app, by name or by path", () => {
    expect([
      banned("packages/web-ui/**/*.ts").includes("@bazhen/web"),
      banned("packages/web-ui/**/*.ts").includes("**/apps/web/**"),
    ]).toEqual([true, true]);
  });

  it("lets only the toast's two modules in packages/web-ui take React Stately", () => {
    expect([
      takesState("apps/web/**/*.ts"),
      takesState("packages/web-ui/**/*.ts"),
      takesState("packages/web-ui/src/toasts.ts"),
      takesState("packages/web-ui/src/Toast.tsx"),
    ]).toEqual([false, false, true, true]);
  });

  it("applies the small-test bans to *.test.ts but not *.medium.test.ts", () => {
    expect([
      banned("scripts/**/*.test.ts").includes("node:child_process"),
      banned("packages/protocol/**/*.test.ts").includes("node:http"),
      banned("scripts/**/*.medium.test.ts").includes("node:fs"),
      banned("tests/support/**/*.test.ts").includes("node:fs"),
      banned("tests/support/**/*.medium.test.ts").includes("node:fs"),
    ]).toEqual([true, true, false, true, false]);
  });
});

describe("the guards' exemptions", () => {
  it("exempts no file from the signal and start guards: no TypeScript sends a signal", () => {
    const guards = ["bazhen/signal-guard", "bazhen/start-guard"];
    const set = config.overrides.flatMap((o) => Object.keys(o.rules));
    expect(set.filter((rule) => guards.includes(rule))).toEqual([]);
  });
});

const ruled = (value: string) =>
  config.overrides.filter((o) => o.rules["bazhen/stdio-guard"] === value).flatMap((o) => o.files);

describe("the ban on async child processes", () => {
  it("is on for all product source, and lifts for no file of it but the app's own ssh and its start of Bazhen", () => {
    expect([ruled("error"), ruled("off")]).toEqual([
      ["apps/*/src/**", "packages/*/src/**"],
      [
        "**/*.test.ts",
        "**/*.test.tsx",
        "**/testing/**",
        "apps/electron/src/remote/ssh.ts",
        "apps/electron/src/starting.ts",
      ],
    ]);
  });
});

describe("the web app's storage ban", () => {
  it("covers the app's and the design system's source, and lifts only for the app's one storage module", () => {
    const banning = config.overrides.filter((o) => Array.isArray(o.rules["no-restricted-globals"]));
    const lifting = config.overrides.filter((o) => o.rules["no-restricted-properties"] === "off");
    expect([banning.flatMap((o) => o.files), lifting.flatMap((o) => o.files)]).toEqual([
      [
        "apps/web/src/**",
        "apps/web/src/shell/**",
        "apps/web/src/host/**",
        "packages/web-ui/src/**",
      ],
      [DEVICE_STORAGE],
    ]);
  });
});

const overridesWith = (value: string) =>
  config.overrides.filter((o) => o.rules["bazhen/icon-only"] === value).flatMap((o) => o.files);

describe("the web app's icon rule", () => {
  it("is on for the app's and the design system's ts and tsx, and off for Icon alone", () => {
    expect([overridesWith("error"), overridesWith("off")]).toEqual([
      [
        "apps/web/src/**/*.ts",
        "apps/web/src/**/*.tsx",
        "packages/web-ui/src/**/*.ts",
        "packages/web-ui/src/**/*.tsx",
      ],
      ["packages/web-ui/src/Icon.tsx"],
    ]);
    expect(config.rules["bazhen/icon-only"]).toBe("off");
  });
});
