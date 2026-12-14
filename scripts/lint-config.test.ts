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
      protocol.filter((group) => group.includes("web")),
    ]).toEqual([
      ["@bazhen/web"],
      ["@bazhen/web", "@bazhen/web/**", "**/apps/web/**", "**/web/src/**"],
    ]);
  });

  it("lets apps/web take React Aria only through its wrappers in src/ui", () => {
    expect([
      banned("apps/web/**/*.ts").includes("react-aria-components"),
      banned("apps/web/src/ui/**/*.ts").includes("react-aria-components"),
      banned("apps/web/src/ui/**/*.ts").includes("**/packages/protocol/**"),
    ]).toEqual([true, false, true]);
  });

  it("lets only the toast's two modules in src/ui take React Stately, and nothing outside src/ui", () => {
    expect([
      takesState("apps/web/**/*.ts"),
      takesState("apps/web/src/ui/**/*.ts"),
      takesState("apps/web/src/ui/toasts.ts"),
      takesState("apps/web/src/ui/Toast.tsx"),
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

describe("the web app's storage ban", () => {
  it("covers all of apps/web/src, and lifts only for its storage module", () => {
    const banning = config.overrides.filter((o) => Array.isArray(o.rules["no-restricted-globals"]));
    const lifting = config.overrides.filter((o) => o.rules["no-restricted-properties"] === "off");
    expect([banning.flatMap((o) => o.files), lifting.flatMap((o) => o.files)]).toEqual([
      ["apps/web/src/**"],
      [DEVICE_STORAGE],
    ]);
  });
});

const overridesWith = (value: string) =>
  config.overrides.filter((o) => o.rules["bazhen/icon-only"] === value).flatMap((o) => o.files);

describe("the web app's icon rule", () => {
  it("is on for every ts and tsx of apps/web/src, and off for Icon alone", () => {
    expect([overridesWith("error"), overridesWith("off")]).toEqual([
      ["apps/web/src/**/*.ts", "apps/web/src/**/*.tsx"],
      ["apps/web/src/ui/Icon.tsx"],
    ]);
    expect(config.rules["bazhen/icon-only"]).toBe("off");
  });
});
