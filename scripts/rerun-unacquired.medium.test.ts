import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";
import { gateNames, reportedBy } from "./rerun-unacquired.ts";

describe("gateNames over CI's workflow", () => {
  it("finds every check that stands for other jobs, so an unacquired leg's run can be rerun", () => {
    const ci = readFileSync(
      fileURLToPath(new URL("../.github/workflows/ci.yml", import.meta.url)),
      "utf8",
    );

    expect([...gateNames(ci)].toSorted()).toEqual([
      "api (ubuntu-24.04)",
      "e2e",
      "falsify",
      "gallery",
      "rust (linux)",
      "rust (macos)",
    ]);
  });

  it("tells which check each leg's run reports to, so a pull request's optional legs aren't rerun", () => {
    const ci = readFileSync(
      fileURLToPath(new URL("../.github/workflows/ci.yml", import.meta.url)),
      "utf8",
    );
    const reports = reportedBy(ci);
    const reporting = (name: string) =>
      [...reports].filter(([, names]) => names.some((n) => n.test(name))).map(([gate]) => gate);

    expect([
      reporting("rust (macos, tests 1/3)"),
      reporting("rust (linux, tests 3/3)"),
      reporting("rust (linux, gates)"),
      reporting("falsify (head 2/3)"),
      reporting("e2e (2/2)"),
      reporting("api (ubuntu-24.04, suites)"),
      reporting("gallery (renderer 2/2)"),
    ]).toEqual([
      ["rust (macos)"],
      ["rust (linux)"],
      ["rust (linux)"],
      ["falsify"],
      ["e2e"],
      ["api (ubuntu-24.04)"],
      ["gallery"],
    ]);
  });
});
