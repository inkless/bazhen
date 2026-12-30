import { execFileSync } from "node:child_process";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { afterEach, beforeEach, expect, it } from "vitest";
import { isReleased, setVersion, versionIn } from "./release-version.ts";

const FILES = {
  "Cargo.toml":
    '[workspace.package]\nedition = "2024"\nversion = "0.1.0-dev"\n\n[workspace.dependencies]\nserde = { version = "1.0.0" }\n',
  "Cargo.lock":
    '[[package]]\nname = "app"\nversion = "0.1.0-dev"\n\n[[package]]\nname = "app-core"\nversion = "0.1.0"\n\n[[package]]\nname = "tool"\nversion = "0.1.0-dev"\n',
  "crates/app/Cargo.toml": '[package]\nname = "app"\nversion.workspace = true\n',
  "crates/app/fuzz/Cargo.lock": '[[package]]\nname = "app"\nversion = "0.1.0-dev"\n',
  "crates/core/Cargo.toml": '[package]\nname = "app-core"\nversion = "0.1.0"\n',
  "crates/core/fuzz/Cargo.lock": '[[package]]\nname = "app-core"\nversion = "0.1.0"\n',
  "crates/tool/Cargo.toml": '[package]\nname = "tool"\nversion.workspace = true\n',
  "package.json": '{\n  "name": "app",\n  "version": "0.1.0-dev",\n  "x": { "version": "1" }\n}\n',
  "apps/electron/package.json": '{\n  "name": "window",\n  "version": "0.1.0-dev",\n  "a": 1\n}\n',
};

let root = "";
const read = (file: string) => readFileSync(join(root, file), "utf8");
beforeEach(() => {
  root = mkdtempSync(join(tmpdir(), "release-version-"));
  for (const [file, text] of Object.entries(FILES)) {
    mkdirSync(dirname(join(root, file)), { recursive: true });
    writeFileSync(join(root, file), text);
  }
  execFileSync("git", ["init", "--quiet"], { cwd: root });
  execFileSync("git", ["add", "."], { cwd: root });
});
afterEach(() => rmSync(root, { recursive: true, force: true }));

it("writes the version everywhere it stands, and nothing else", () => {
  setVersion(root, "0.2.0-beta.1");
  expect(versionIn(root)).toBe("0.2.0-beta.1");
  for (const [file, text] of Object.entries(FILES)) {
    expect(read(file)).toBe(text.replaceAll("0.1.0-dev", "0.2.0-beta.1"));
  }
});

it("names each file where they don't agree", () => {
  writeFileSync(join(root, "package.json"), FILES["package.json"].replace("-dev", ""));
  expect(() => versionIn(root)).toThrow(
    /^Cargo\.toml says 0\.1\.0-dev, package\.json says 0\.1\.0, apps\/electron\/package\.json says/,
  );
});

it("takes a release's version, a beta's and main's, and no other", () => {
  for (const version of [
    "v0.2.0",
    "0.2",
    "0.2.0-rc.1",
    "0.2.0-beta",
    "00.2.0",
    "0.2.0-dev+a",
    "",
  ]) {
    expect(() => setVersion(root, version)).toThrow("is no version");
  }
  expect(read("Cargo.toml")).toBe(FILES["Cargo.toml"]);
  setVersion(root, "0.2.1-dev");
  expect(versionIn(root)).toBe("0.2.1-dev");
  expect(["0.2.0", "0.2.0-beta.12", "0.2.1-dev"].map(isReleased)).toEqual([true, true, false]);
});

it("is one in this repository", () => {
  expect(versionIn(fileURLToPath(new URL("..", import.meta.url)))).toMatch(/^\d+\.\d+\.\d+/);
});
