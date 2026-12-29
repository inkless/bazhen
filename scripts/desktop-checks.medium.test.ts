import {
  chmodSync,
  cpSync,
  mkdirSync,
  mkdtempSync,
  rmSync,
  symlinkSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { afterEach, beforeEach, expect, it } from "vitest";
import {
  codeOf,
  differences,
  fuseFailures,
  ownerFailures,
  sandboxFailures,
} from "./desktop-checks.ts";

let folder = "";
beforeEach(() => {
  folder = mkdtempSync(join(tmpdir(), "desktop-checks-"));
});
afterEach(() => rmSync(folder, { recursive: true }));

it("finds a file of ours that gives up Chromium's sandbox, and none of Electron's own", () => {
  writeFileSync(join(folder, "AppRun"), 'exec "$app" --no-sandbox "$@"\n');
  writeFileSync(join(folder, "electron"), "--no-sandbox");
  expect(sandboxFailures(folder, (file) => file.endsWith("/electron"))).toEqual([
    `${folder}/AppRun names no-sandbox`,
  ]);
});

it("finds a program that lends its owner's rights to whoever runs it", () => {
  writeFileSync(join(folder, "chrome-sandbox"), "");
  chmodSync(join(folder, "chrome-sandbox"), 0o4755);
  expect(sandboxFailures(folder, () => true)).toEqual([
    `${folder}/chrome-sandbox runs with its owner's rights`,
  ]);
});

it("has the app's archive hold its built code, without tests and what installs a build", () => {
  const sources = ["main.ts", "page.test.ts", "preload.cts", "install/main.ts", "notes.md"];
  expect(codeOf(sources)).toEqual([
    "Geist-Variable.woff2",
    "dist/main.js",
    "dist/preload.cjs",
    "package.json",
  ]);
});

/** A program with the fuses `wire`, as Electron's has them: which form, how many, a digit for each. */
const program = (wire: string) => {
  const path = join(folder, "app");
  const head = Buffer.from([1, wire.length]);
  writeFileSync(
    path,
    Buffer.concat([Buffer.from("dL7pKGdnNz796PbbjQWNKmHXBZaB9tsX"), head, Buffer.from(wire)]),
  );
  return path;
};

// In Electron's order: runAsNode, cookieEncryption, nodeOptions, nodeCliInspect, asar integrity,
// only from the asar, the browser's own snapshot, file's extra rights.
it("reads the fuses from the finished program", async () => {
  expect(await fuseFailures(program("00001100"))).toEqual([]);
  const path = program("10111011");
  expect(await fuseFailures(path)).toEqual([
    `${path}: the fuse runAsNode isn't off`,
    `${path}: the fuse nodeOptions isn't off`,
    `${path}: the fuse nodeCliInspect isn't off`,
    `${path}: the fuse grantFileProtocolExtraPrivileges isn't off`,
    `${path}: the fuse onlyLoadAppFromAsar isn't on`,
    `${path}: the fuse browserV8Snapshot isn't off`,
  ]);
});

/** A line of what dpkg-deb lists. */
const listed = (rights: string, owner: string) => `${rights} ${owner} 10 2026-12-29 06:08 ./a`;

it("finds a file of the package that another than root may change", () => {
  const good = [
    listed("-rwxr-xr-x", "root/root"),
    listed("drwxr-xr-x", "0/0"),
    listed("lrwxrwxrwx", "root/root"),
  ];
  const bad = [
    listed("-rw-rw-r--", "root/root"),
    listed("-rw-r--rw-", "0/0"),
    listed("-rw-r--r--", "anna/anna"),
  ];
  expect(ownerFailures([...good, ...bad])).toEqual(bad);
});

it("finds each file that isn't the same in two folders", () => {
  const [one, other] = [join(folder, "one"), join(folder, "other")];
  mkdirSync(one);
  for (const name of ["same", "text", "rights", "gone"]) writeFileSync(join(one, name), name);
  symlinkSync("same", join(one, "link"));
  cpSync(one, other, { recursive: true, verbatimSymlinks: true });
  expect(differences(one, other)).toEqual([]);
  writeFileSync(join(other, "text"), "another");
  chmodSync(join(other, "rights"), 0o755);
  rmSync(join(other, "gone"));
  rmSync(join(other, "link"));
  symlinkSync("text", join(other, "link"));
  expect(differences(one, other)).toEqual(
    ["gone", "link", "rights", "text"].map(
      (path) => `${path} isn't the same in ${one} and ${other}`,
    ),
  );
});
