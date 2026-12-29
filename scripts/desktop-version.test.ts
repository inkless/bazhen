import { expect, it } from "vitest";
import { versionOf } from "./desktop-version.ts";

it("is what Bazhen says, with the commit of a build between releases", () => {
  expect(versionOf("bazhen 0.1.0-beta.2\n", "0.1.0-beta.2")).toBe("0.1.0-beta.2");
  expect(versionOf("bazhen 0.1.0-dev+5df8a4d-dirty\n", "0.1.0-dev")).toBe(
    "0.1.0-dev+5df8a4d-dirty",
  );
});

it.each(["0.1.0", "0.1.0-beta.1", "0.1.0-beta.20"])("stops where the app is %s", (app) => {
  expect(() => versionOf("bazhen 0.1.0-beta.2\n", app)).toThrow(
    `The app is ${app} in apps/electron/package.json, and Bazhen is 0.1.0-beta.2.`,
  );
});

it("stops where Bazhen says no version", () => {
  expect(() => versionOf("bazhen: no such option\n", "0.1.0")).toThrow("isn't a version");
});
