import { expect, it } from "vitest";
import { archiveName } from "./release-archive.ts";

const SYSTEM = "aarch64-apple-darwin";

it("names an archive by what its own bazhen says, between releases with the commit", () => {
  const built = archiveName("bazhen 0.1.0-dev+52b92b426-dirty\n", SYSTEM, true);
  expect(built).toBe("bazhen-0.1.0-dev+52b92b426-dirty-aarch64-apple-darwin");
  expect(archiveName("bazhen 0.2.0\n", SYSTEM, false)).toBe("bazhen-0.2.0-aarch64-apple-darwin");
});

it("refuses a release's number on changed files, and a version that isn't one", () => {
  expect(() => archiveName("bazhen 0.2.0\n", SYSTEM, true)).toThrow("changed files");
  expect(() => archiveName("bazhen 0.1.0-dev\n", SYSTEM, false)).toThrow("names no commit");
  expect(() => archiveName("0.2.0/../x\n", SYSTEM, false)).toThrow("isn't a version");
});
