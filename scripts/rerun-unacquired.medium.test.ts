import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";
import { WORKFLOWS, checksOf } from "./rerun-unacquired.ts";

const read = (path: string) =>
  readFileSync(fileURLToPath(new URL(`../${path}`, import.meta.url)), "utf8");

const reportingIn = (reports: Map<string, RegExp[]>) => (name: string) =>
  [...reports].filter(([, names]) => names.some((n) => n.test(name))).map(([gate]) => gate);

describe("the checks of CI's workflow", () => {
  it("finds every check that stands for other jobs, so an unacquired leg's run can be rerun", () => {
    const { gates } = checksOf(".github/workflows/ci.yml", read);

    expect([...gates].toSorted()).toEqual([
      "api (ubuntu-24.04)",
      "e2e",
      "falsify",
      "gallery",
      "macos / rust (macos)",
      "rust (linux)",
    ]);
  });

  it("tells which check each leg's run reports to, so a pull request's optional legs aren't rerun", () => {
    const reporting = reportingIn(checksOf(".github/workflows/ci.yml", read).reports);

    expect([
      reporting("macos / rust (macos, tests 1/3)"),
      reporting("rust (linux, tests 3/3)"),
      reporting("rust (linux, gates)"),
      reporting("falsify (head 2/3)"),
      reporting("e2e (5/5)"),
      reporting("e2e (task-files)"),
      reporting("api (ubuntu-24.04, suites)"),
      reporting("gallery (renderer 10/10)"),
    ]).toEqual([
      ["macos / rust (macos)"],
      ["rust (linux)"],
      ["rust (linux)"],
      ["falsify"],
      ["e2e"],
      ["e2e"],
      ["api (ubuntu-24.04)"],
      ["gallery"],
    ]);
  });
});

describe("the checks of the macOS workflow started alone", () => {
  it("are its own gate and legs, under no caller's name", () => {
    const { gates, reports } = checksOf(".github/workflows/macos.yml", read);

    expect([...gates]).toEqual(["rust (macos)"]);
    expect(reportingIn(reports)("rust (macos, tests 2/3)")).toEqual(["rust (macos)"]);
  });
});

describe("the workflows whose runs are rerun", () => {
  it("are the ones whose completion starts the rerun", () => {
    const listened = /^ {4}workflows: \[(.*)\]$/m.exec(
      read(".github/workflows/rerun-unacquired.yml"),
    )?.[1];
    const named = WORKFLOWS.map((path) => /^name: (.+)$/m.exec(read(path))?.[1]);

    expect(listened?.split(",").map((name) => name.trim())).toEqual(named);
  });
});
