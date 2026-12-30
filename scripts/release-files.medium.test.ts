import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { gzipSync } from "node:zlib";
import { afterEach, beforeEach, expect, it } from "vitest";
import { PROTOCOL_FILE } from "./holder-major.ts";
import { filesOf, gather, listed } from "./release-files.ts";
import { tarred } from "./tar.ts";

const HELD = [
  "bazhen",
  "bazhen-daemon",
  "bazhen-holder",
  "bazhen-hook",
  "install.json",
  "licences.txt",
];
const TOLD = { date: "2027-02-14", commit: "abc", repository: "ada/app", out: [""] };

let root = "";
const put = (path: string, data: string | Buffer) => {
  mkdirSync(dirname(join(root, path)), { recursive: true });
  writeFileSync(join(root, path), data);
  return join(root, path);
};
const read = (file: string) => readFileSync(join(root, "out", file), "utf8");
/** The files of `version`, small ones, as the lists have them. */
const built = (version: string) =>
  filesOf(version).map((name) => {
    const data = Buffer.from("x");
    const files = HELD.map((held) => ({
      name: `${name.replace(".tar.gz", "")}/${held}`,
      mode: 0o644,
      data,
    }));
    return listed(
      put(`built/${name}`, name.endsWith(".tar.gz") ? gzipSync(tarred(files, 0)) : data),
    );
  });
beforeEach(() => {
  root = mkdtempSync(join(tmpdir(), "release-files-"));
  put(PROTOCOL_FILE, 'pub const PROTOCOL_VERSION: &str = "1.9";\n');
});
afterEach(() => rmSync(root, { recursive: true, force: true }));

it("writes what is said of a release beside its files", () => {
  put("release/notes/0.2.0-beta.1.md", "- One press.\n\nMore.\n");
  const files = built("0.2.0-beta.1");
  expect(gather(root, join(root, "out"), files, TOLD)).toBe("0.2.0-beta.1");
  expect(JSON.parse(read("latest.json"))).toEqual({
    version: "0.2.0-beta.1",
    date: "2027-02-14",
    news: ["One press."],
    holder: "1.0",
  });
  const names = [...files.map(({ name }) => name), "latest.json"];
  expect(read("SHA256SUMS").match(/(?<= {2}).*$/gm)).toEqual(names);
  expect(read("SHA256SUMS")).toContain(
    `${listed(join(root, "out/latest.json")).sha256}  latest.json`,
  );
  expect(read("text.md")).toMatch(
    /^- One press\.\n\nMore\.\n\nBuilt from abc\..*--repo ada\/app`\.\n$/,
  );
  expect(JSON.parse(read("mark.json"))).toEqual({ prerelease: false, latest: true });
});

it("needs the notes of a release, and none for a trial between two", () => {
  expect(() => gather(root, join(root, "out"), built("0.2.0"), TOLD)).toThrow("notes/0.2.0.md");
  expect(gather(root, join(root, "out"), built("0.2.0-dev+abc"), TOLD)).toBe("0.2.0");
});

it("writes nothing where a file is missing", () => {
  put("release/notes/0.2.0.md", "- New.\n");
  const files = built("0.2.0").slice(0, -1);
  expect(() => gather(root, join(root, "out"), files, TOLD)).toThrow("arm64.zip is missing");
  expect(() => read("latest.json")).toThrow("ENOENT");
});
