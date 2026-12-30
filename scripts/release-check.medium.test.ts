import { execFileSync } from "node:child_process";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { afterEach, beforeEach, expect, it } from "vitest";
import { fileFailures } from "./release-check.ts";

let root = "";
function put(file: string, text: string): void {
  mkdirSync(dirname(join(root, file)), { recursive: true });
  writeFileSync(join(root, file), text);
}
/** A checkout of `version`, whose package.json says `other`. */
function checkout(version: string, other = version): void {
  put("Cargo.toml", `[workspace.package]\nversion = "${version}"\n`);
  put("Cargo.lock", `name = "app"\nversion = "${version}"\n`);
  put("crates/app/Cargo.toml", 'name = "app"\nversion.workspace = true\n');
  put("package.json", `{\n  "version": "${other}",\n  "a": 1\n}\n`);
  put("apps/electron/package.json", `{\n  "version": "${version}",\n  "a": 1\n}\n`);
  execFileSync("git", ["init", "--quiet"], { cwd: root });
  execFileSync("git", ["add", "."], { cwd: root });
}
beforeEach(() => {
  root = mkdtempSync(join(tmpdir(), "release-check-"));
});
afterEach(() => rmSync(root, { recursive: true, force: true }));

it("wants a release's version, the same everywhere, and its notes", () => {
  checkout("0.2.0-dev");
  expect(fileFailures(root)).toEqual([expect.stringContaining("0.2.0-dev, a version between")]);
  checkout("0.2.0", "0.2.0-beta.1");
  expect(() => fileFailures(root)).toThrow("package.json says 0.2.0-beta.1");
  checkout("0.2.0");
  expect(fileFailures(root)).toEqual([expect.stringContaining("release/notes/0.2.0.md")]);
  put("release/notes/0.2.0.md", "It is here.\n");
  expect(fileFailures(root)).toEqual([expect.stringContaining("no list of what is new")]);
  put("release/notes/0.2.0.md", "- It is here.\n");
  expect(fileFailures(root)).toEqual([]);
});
