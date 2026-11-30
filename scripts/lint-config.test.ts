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

const banned = (glob: string) => patterns(glob).flatMap((p) => p.group);

/** The group of the pattern that bans host-guard by module path, empty where there is none. */
const deep = (glob: string) =>
  patterns(glob).find((p) => p.group[0] === "**/host-guard/src/**")?.group ?? [];

describe("generated oxlint config", () => {
  it("bans every form of a runtime-holder import from apps/web, and no package the workspace lacks", () => {
    const web = banned("apps/web/**/*.ts");
    expect([
      web.filter((group) => /^@bazhen\/[^/*]+$/.test(group)),
      web.filter((group) => group.includes("runtime-holder")),
    ]).toEqual([
      ["@bazhen/runtime-holder", "@bazhen/protocol"],
      [
        "@bazhen/runtime-holder",
        "@bazhen/runtime-holder/**",
        "**/packages/runtime-holder/**",
        "**/runtime-holder/src/**",
      ],
    ]);
  });

  it("lets apps/web take React Aria only through its wrappers in src/ui", () => {
    expect([
      banned("apps/web/**/*.ts").includes("react-aria-components"),
      banned("apps/web/src/ui/**/*.ts").includes("react-aria-components"),
      banned("apps/web/src/ui/**/*.ts").includes("@bazhen/runtime-holder"),
    ]).toEqual([true, false, true]);
  });

  it("lets host-guard be imported by path nowhere outside it, but by its index from the scripts", () => {
    expect([
      deep("apps/web/**/*.ts"),
      deep("scripts/**/*.ts"),
      deep("**/*.ts"),
      deep("packages/host-guard/**/*.ts"),
    ]).toEqual([
      ["**/host-guard/src/**"],
      ["**/host-guard/src/**", "!**/host-guard/src/index.ts"],
      ["**/host-guard/src/**"],
      [],
    ]);
  });

  it("puts the ban for files no area covers first, so each area's own override replaces it", () => {
    expect(config.overrides[0]?.files).toEqual(["**/*.ts", "**/*.tsx"]);
  });

  it("applies the small-test bans to *.test.ts but not *.medium.test.ts", () => {
    expect([
      banned("scripts/**/*.test.ts").includes("node:child_process"),
      banned("packages/protocol/**/*.test.ts").includes("node:http"),
      banned("packages/host-guard/**/*.medium.test.ts").includes("node:fs"),
    ]).toEqual([true, true, false]);
  });
});

const offFor = (rule: "bazhen/start-guard" | "bazhen/signal-guard") =>
  config.overrides.filter((o) => o.rules[rule] === "off").flatMap((o) => o.files);

describe("the guards' exemptions", () => {
  it("lets all of host-guard pass its starts around, but only its signal module send a signal", () => {
    expect(offFor("bazhen/start-guard")).toEqual(["packages/host-guard/src/**"]);
    expect(offFor("bazhen/signal-guard")).toEqual(["packages/host-guard/src/signal.ts"]);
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
