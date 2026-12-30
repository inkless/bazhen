import { expect, it } from "vitest";
import { markOf } from "./release-mark.ts";

const LATEST = { prerelease: false, latest: true };
const OLDER = { prerelease: false, latest: false };
const PRERELEASE = { prerelease: true, latest: false };

it("has a beta be the latest until there is a full release", () => {
  expect(markOf("v0.1.0-beta.1", [])).toEqual(LATEST);
  expect(markOf("v0.1.0-beta.10", ["v0.1.0-beta.9", "v0.1.0-beta.1"])).toEqual(LATEST);
  expect(markOf("v0.1.0-beta.2", ["v0.1.0-beta.3"])).toEqual(OLDER);
});

it("marks a beta as a pre-release once there is a full one, whichever is newer", () => {
  expect(markOf("v0.2.0-beta.1", ["v0.1.0-beta.1", "v0.1.0"])).toEqual(PRERELEASE);
  expect(markOf("v0.1.0-beta.3", ["v0.1.0"])).toEqual(PRERELEASE);
});

it("has a full release be the latest, but for one that mends an older", () => {
  expect(markOf("v0.1.0", ["v0.1.0-beta.1", "v0.2.0-beta.1"])).toEqual(LATEST);
  expect(markOf("v0.10.0", ["v0.9.1", "v0.2.0"])).toEqual(LATEST);
  expect(markOf("v0.1.1", ["v0.1.0", "v0.2.0"])).toEqual(OLDER);
});

it("passes over itself, for a run made again, and over what is no release of ours", () => {
  expect(markOf("v0.1.0", ["v0.1.0", "nightly", "v9"])).toEqual(LATEST);
});
