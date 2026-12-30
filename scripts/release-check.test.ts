import { expect, it } from "vitest";
import { type CheckRun, commitFailures, type Facts, notGreen } from "./release-check.ts";

const ran = (name: string, conclusion: string | null = "success"): CheckRun => ({
  name,
  status: conclusion === null ? "in_progress" : "completed",
  conclusion,
});
const MAC = ran("macos / rust (macos)");
const GOOD: Facts = {
  head: "abc",
  onMain: true,
  tag: "v0.2.0",
  required: ["e2e", "falsify"],
  runs: [ran("e2e"), ran("falsify", "skipped"), MAC, ran("fuzz", "failure")],
  out: ["v0.1.0"],
};
const failures = (facts: Partial<Facts>) => commitFailures("0.2.0", { ...GOOD, ...facts });

it("lets a commit of main go whose required checks and Mac are green, by its tag or by hand", () => {
  expect(failures({})).toEqual([]);
  expect(failures({ tag: undefined })).toEqual([]);
});

it("stops at a commit off main, another version's tag, and a version that is out", () => {
  expect(failures({ onMain: false })).toEqual(["abc isn't on main."]);
  expect(failures({ tag: "v0.2.1" })).toEqual(["The tag is v0.2.1, and this is 0.2.0."]);
  expect(failures({ out: ["v0.1.0", "v0.2.0"] })).toEqual([
    "v0.2.0 is out already. It is never made again, and its tag stays where it is.",
  ]);
});

it("stops at a check that is red, was cancelled, runs still, or never ran", () => {
  const required = ["e2e", "api"];
  expect(notGreen(required, [ran("e2e", "failure"), ran("api")])).toEqual(["e2e: failure"]);
  expect(notGreen(required, [ran("e2e", "cancelled"), ran("api", null)])).toEqual([
    "e2e: cancelled",
    "api: in_progress",
  ]);
  expect(notGreen(required, [ran("e2e"), ran("e2e", "failure")])).toEqual([
    "e2e: failure",
    "api: never ran on this commit",
  ]);
  expect(failures({ runs: GOOD.runs.filter((run) => run !== MAC) })).toEqual([
    "macos / rust (macos): never ran on this commit",
  ]);
});

it("passes over a skip beside a run of the same check that passed, and over no other", () => {
  expect(notGreen(["e2e"], [ran("e2e"), ran("e2e", "skipped")])).toEqual([]);
  expect(notGreen(["e2e"], [ran("e2e", "failure"), ran("e2e", "skipped")])).toEqual([
    "e2e: failure",
    "e2e: skipped",
  ]);
});

it("takes no other check's skip for green, nor an answer that requires nothing", () => {
  expect(notGreen(["e2e"], [ran("e2e", "skipped")])).toEqual(["e2e: skipped"]);
  expect(failures({ required: [] })).toEqual(["GitHub names no check that main requires."]);
});
