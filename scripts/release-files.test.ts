import { expect, it } from "vitest";
import {
  filesOf,
  type Listed,
  numberOf,
  setFailures,
  sumsOf,
  versionOfFiles,
} from "./release-files.ts";

const SHA = "0a".repeat(32);
const HELD = [
  "bazhen",
  "bazhen-daemon",
  "bazhen-holder",
  "bazhen-hook",
  "install.json",
  "licences.txt",
];
const file = (name: string, holds: readonly string[] = HELD): Listed => ({
  name,
  size: 5,
  sha256: SHA,
  ...(name.endsWith(".tar.gz") && {
    holds: holds.map((held) => `${name.replace(".tar.gz", "")}/${held}`),
  }),
});
const VERSION = "0.2.0-beta.1";
const WHOLE = filesOf(VERSION).map((name) => file(name));
const [archive = file("")] = WHOLE;

it("takes the nine files a release is built of", () => {
  expect(WHOLE.map(({ name }) => name)).toEqual([
    "bazhen-0.2.0-beta.1-x86_64-unknown-linux-gnu.tar.gz",
    "bazhen-0.2.0-beta.1-aarch64-unknown-linux-gnu.tar.gz",
    "bazhen-0.2.0-beta.1-aarch64-apple-darwin.tar.gz",
    "bazhen-desktop_0.2.0-beta.1_amd64.deb",
    "bazhen-desktop_0.2.0-beta.1_arm64.deb",
    "Bazhen-0.2.0-beta.1-x86_64.AppImage",
    "Bazhen-0.2.0-beta.1-arm64.AppImage",
    "Bazhen-0.2.0-beta.1-arm64.dmg",
    "Bazhen-0.2.0-beta.1-arm64.zip",
  ]);
  expect(setFailures(VERSION, WHOLE)).toEqual([]);
});

it("stops where one is missing, there twice, empty, or no file of this version", () => {
  expect(setFailures(VERSION, WHOLE.slice(1))).toEqual([`${archive.name} is missing`]);
  expect(setFailures(VERSION, [...WHOLE, archive])).toEqual([
    `${archive.name} is there more than once`,
  ]);
  const older = file("Bazhen-0.1.0-arm64.dmg");
  expect(setFailures(VERSION, [...WHOLE, older])).toEqual([`${older.name} is no file of it`]);
  expect(setFailures(VERSION, [{ ...archive, size: 0 }, ...WHOLE.slice(1)])).toEqual([
    `${archive.name} is empty`,
  ]);
});

it("holds an archive to the six files and the size that an update takes", () => {
  const others = WHOLE.slice(1);
  for (const held of [HELD.slice(1), [...HELD, "more"], []]) {
    expect(setFailures(VERSION, [file(archive.name, held), ...others])).toEqual([
      expect.stringContaining(`${archive.name} holds `),
    ]);
  }
  const { holds, ...unlisted } = archive;
  expect(holds).toHaveLength(6);
  expect(setFailures(VERSION, [unlisted, ...others])).toHaveLength(1);
  expect(setFailures(VERSION, [{ ...archive, size: 200 * 1024 * 1024 + 1 }, ...others])).toEqual([
    expect.stringContaining("more than an update takes"),
  ]);
});

it("writes the sums as sha256sum does, which an update looks for by name", () => {
  expect(sumsOf([archive, file("b")])).toBe(`${SHA}  ${archive.name}\n${SHA}  b\n`);
});

it("is of the version its archive names, tried between releases as the number to come", () => {
  expect(versionOfFiles(WHOLE)).toBe(VERSION);
  expect(() => versionOfFiles(WHOLE.slice(1))).toThrow("no archive for Linux on x86-64");
  expect(["0.2.0-dev+52b92b426", "0.2.0", VERSION].map(numberOf)).toEqual([
    "0.2.0",
    "0.2.0",
    VERSION,
  ]);
});
