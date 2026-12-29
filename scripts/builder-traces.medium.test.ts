import { mkdirSync, mkdtempSync, realpathSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { gzipSync } from "node:zlib";
import { afterEach, beforeEach, expect, it } from "vitest";
import { type Builder, foldersOf, traceFailures } from "./builder-traces.ts";
import { packed } from "./page-pack.ts";

const ANNA: Builder = { computer: "annas-desk", user: "anna", folders: ["/home/anna"] };

let folder = "";
beforeEach(() => {
  folder = mkdtempSync(join(tmpdir(), "traces-"));
});
afterEach(() => rmSync(folder, { recursive: true }));

/** What is said of a file named `name` that holds `data`, without where it lies. */
const saidOf = (name: string, data: string | Buffer) => {
  writeFileSync(join(folder, name), data);
  return traceFailures(folder, ANNA).map((line) => line.replace(`${folder}/`, ""));
};

it("finds the builder's folder, computer and name", () => {
  expect(saidOf("a", "in /home/anna/src/main.rs")).toEqual([
    "a has the folder /home/anna",
    "a has the user's name, anna",
  ]);
  expect(saidOf("a", "built on annas-desk.")).toEqual(["a has the computer's name, annas-desk"]);
  expect(saidOf("a", "anna@example")).toEqual(["a has the user's name, anna"]);
});

it("finds them in text of two bytes a letter, from an odd place too", () => {
  const wide = Buffer.from("/home/anna", "utf16le");
  expect(saidOf("a", wide)).toEqual(["a has the folder /home/anna"]);
  expect(saidOf("a", Buffer.concat([Buffer.from("x"), wide]))).toEqual([
    "a has the folder /home/anna",
  ]);
});

it("passes over a longer word, a name alone, and where everybody finds Bazhen", () => {
  expect(saidOf("a", "/home/annabel, anna, annas-desktop, https://example.org")).toEqual([]);
  writeFileSync(join(folder, "a"), "https://github.com/inkless/bazhen/issues");
  expect(traceFailures(folder, { ...ANNA, user: "inkless" })).toEqual([]);
});

it("looks inside what is packed: an archive, and the page in a program", async () => {
  expect(saidOf("a.tar.gz", gzipSync("/home/anna/x"))).toContain(
    "a.tar.gz (unpacked) has the folder /home/anna",
  );
  rmSync(join(folder, "a.tar.gz"));
  const page = await packed(new Map([["index.html", Buffer.from("on annas-desk")]]));
  expect(saidOf("bazhen", Buffer.concat([Buffer.from("ELF"), page]))).toEqual([
    "bazhen: index.html has the computer's name, annas-desk",
  ]);
});

it("looks at the names of files, and at where links lead", () => {
  mkdirSync(join(folder, "annas-desk"));
  writeFileSync(join(folder, "annas-desk/a"), "");
  symlinkSync("/home/anna/a", join(folder, "b"));
  expect(traceFailures(folder, ANNA)).toEqual([
    `${folder}/annas-desk/a has the computer's name, annas-desk`,
    `${folder}/b, a link, names the folder /home/anna`,
    `${folder}/b, a link, names the user's name, anna`,
  ]);
});

it("knows a folder by both its names, and a Mac's own by the one its passing files are in", () => {
  const real = realpathSync(folder);
  mkdirSync(join(folder, "private/var/x1/T"), { recursive: true });
  mkdirSync(join(folder, "home"));
  symlinkSync(join(folder, "private/var"), join(folder, "var"));
  expect(foldersOf(join(folder, "home/"), "/", join(folder, "var/x1/T"))).toEqual(
    expect.arrayContaining([join(folder, "var/x1"), join(real, "private/var/x1")]),
  );
  expect(foldersOf(join(folder, "home"), join(folder, "home"), "/tmp")).not.toContain("/tmp");
});

it("passes over a file that is known to be another's", () => {
  writeFileSync(join(folder, "a"), "on annas-desk");
  expect(traceFailures(folder, ANNA, () => true)).toEqual([]);
});
