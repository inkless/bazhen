import {
  chmodSync,
  existsSync,
  lstatSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  readdirSync,
  readlinkSync,
  realpathSync,
  renameSync,
  rmSync,
  statSync,
  symlinkSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import {
  FILES,
  type Places,
  installedIn,
  isWhole,
  link,
  nameOf,
  placesIn,
  put,
  replace,
  tidy,
  turnTo,
  whyNot,
} from "./programs.ts";

let dir = "";
let places: Places = { root: "", command: "" };
beforeEach(() => {
  dir = realpathSync(mkdtempSync(join(tmpdir(), "bazhen-programs-")));
  places = placesIn(dir);
});
afterEach(() => {
  rmSync(dir, { recursive: true, force: true });
});

/** An app's own programs, whose files say `text`. */
function carried(text: string): string {
  const folder = join(dir, `app-${text}`);
  mkdirSync(folder);
  for (const name of FILES) {
    writeFileSync(join(folder, name), `${name} ${text}`);
    chmodSync(join(folder, name), name.startsWith("bazhen") ? 0o755 : 0o644);
  }
  return folder;
}
const said = (folder: string) => readFileSync(join(folder, "bazhen"), "utf8");
const there = () => readdirSync(places.root).toSorted();
const V = "0.1.0-dev+52b92b426";

describe("putting an app's programs on this computer", () => {
  it("makes a folder of the version with each file, the programs to be run", async () => {
    const folder = await put(carried("a"), places, V);
    expect([folder, there()]).toEqual([join(places.root, V), [V]]);
    expect(readdirSync(folder).toSorted()).toEqual([...FILES].toSorted());
    expect(FILES.map((name) => statSync(join(folder, name)).mode & 0o100)).toEqual([
      0o100, 0o100, 0o100, 0o100, 0, 0,
    ]);
  });

  it("leaves the same files there as they are", async () => {
    const app = carried("a");
    const folder = await put(app, places, V);
    const before = statSync(join(folder, "bazhen")).ino;
    await put(app, places, V);
    expect(statSync(join(folder, "bazhen")).ino).toBe(before);
  });

  it("puts others under the same version in their place, and leaves nothing of the old", async () => {
    await put(carried("a"), places, V);
    const folder = await put(carried("b"), places, V);
    expect([said(folder), there()]).toEqual(["bazhen b", [V]]);
  });

  it("begins anew where a copy was cut short", async () => {
    const fresh = join(places.root, `${V}.new`);
    mkdirSync(fresh, { recursive: true });
    writeFileSync(join(fresh, "bazhen"), "half");
    const folder = await put(carried("a"), places, V);
    expect([said(folder), there()]).toEqual(["bazhen a", [V]]);
  });

  it("mends a stop between the two renames, which left no such version", async () => {
    const folder = await put(carried("a"), places, V);
    await turnTo(places, V);
    renameSync(folder, `${folder}.old`);
    mkdirSync(`${folder}.new`);
    const between = installedIn(places);
    await put(carried("b"), places, V);
    const mended = installedIn(places);
    expect([between, mended, there()]).toEqual([null, folder, [V, "current"]]);
    expect(said(folder)).toBe("bazhen b");
  });

  it("has the old version back where the new one can't take its place", async () => {
    const folder = await put(carried("a"), places, V);
    const came = await replace(folder, `${folder}.new`).catch(String);
    expect(came).toMatch(/^Error: ENOENT/);
    expect(there()).toEqual([V]);
    expect(said(folder)).toBe("bazhen a");
  });

  it("leaves nothing half made where it fails", async () => {
    const app = carried("a");
    rmSync(join(app, "licences.txt"));
    await expect(put(app, places, V)).rejects.toThrow(/licences\.txt/);
    expect(there()).toEqual([]);
  });

  it("takes no version that would lead elsewhere", async () => {
    const came = await put(carried("a"), places, "../0.1.0").catch(String);
    expect(came).toBe('Error: "../0.1.0" isn\'t a version');
  });
});

describe("the version in use", () => {
  it("is a folder of its own, whichever way the link to it leads later", async () => {
    await put(carried("a"), places, "0.1.0");
    await put(carried("b"), places, "0.2.0");
    await turnTo(places, "0.1.0");
    const first = installedIn(places);
    await turnTo(places, "0.2.0");
    expect([first, installedIn(places)]).toEqual([
      join(places.root, "0.1.0"),
      join(places.root, "0.2.0"),
    ]);
  });

  it("is none where nothing is there, or a file is missing", async () => {
    const before = installedIn(places);
    const folder = await put(carried("a"), places, V);
    const unturned = installedIn(places);
    await turnTo(places, V);
    rmSync(join(folder, "bazhen-holder"));
    expect([before, unturned, installedIn(places)]).toEqual([null, null, null]);
  });

  it("is whole only with programs that can be run", () => {
    const folder = carried("a");
    const before = isWhole(folder);
    chmodSync(join(folder, "bazhen-hook"), 0o644);
    expect([before, isWhole(folder)]).toEqual([true, false]);
  });

  it("stays as what was left beside it is cleared away", async () => {
    await put(carried("a"), places, V);
    await turnTo(places, V);
    mkdirSync(join(places.root, `${V}.old`));
    await tidy(places);
    expect(there()).toEqual([V, "current"]);
  });

  it("is cleared of nothing but what a step of its own leaves", async () => {
    const left = [`${V}.new`, `${V}.old`, "current.new"];
    const others = ["current-2.new", "letter.new", "photos.old"];
    for (const name of [...left, ...others])
      mkdirSync(join(places.root, name), { recursive: true });
    await tidy(places);
    expect(there()).toEqual(others);
  });
});

describe("the command in ~/.local/bin", () => {
  it("leads to the version in use, and goes along to the next", async () => {
    for (const [text, version] of [
      ["a", "0.1.0"],
      ["b", "0.2.0"],
    ] as const) {
      await put(carried(text), places, version);
      await turnTo(places, version);
      await link(places);
    }
    expect(readFileSync(places.command, "utf8")).toBe("bazhen b");
    expect(nameOf(places)).toBe("ours");
    expect(readdirSync(dirname(places.command))).toEqual(["bazhen"]);
  });

  it("is made in place of a link of this install's that leads nowhere", async () => {
    mkdirSync(dirname(places.command), { recursive: true });
    symlinkSync(join(places.root, "0.0.9", "bazhen"), places.command);
    await link(places);
    expect(readlinkSync(places.command)).toBe(join(places.root, "current", "bazhen"));
  });

  it("is renewed by way of no file but its own, whatever is beside it", async () => {
    const folder = dirname(places.command);
    mkdirSync(folder, { recursive: true });
    symlinkSync(join(places.root, "0.0.9", "bazhen"), places.command);
    // One that a set-up cut short left, and one of the person's.
    symlinkSync(join(places.root, "0.0.9", "bazhen"), join(folder, ".bazhen-app.new"));
    writeFileSync(join(folder, "bazhen.new"), "the person's");
    await link(places);
    expect(readlinkSync(places.command)).toBe(join(places.root, "current", "bazhen"));
    expect(readdirSync(folder).toSorted()).toEqual(["bazhen", "bazhen.new"]);
  });

  it("stays as it was where something else has the name that leads to it", async () => {
    const folder = dirname(places.command);
    const fresh = join(folder, ".bazhen-app.new");
    mkdirSync(folder, { recursive: true });
    const before = join(places.root, "0.0.9", "bazhen");
    symlinkSync(before, places.command);
    writeFileSync(fresh, "the person's");
    const came = await link(places).then(() => "linked", String);
    expect(came).toMatch(/^Error: EEXIST/);
    expect([readFileSync(fresh, "utf8"), readlinkSync(places.command)]).toEqual([
      "the person's",
      before,
    ]);
  });

  it.each([
    ["a program", (path: string) => writeFileSync(path, "another")],
    ["a link elsewhere", (path: string) => symlinkSync("/opt/bazhen", path)],
    ["a link to a folder named alike", (path: string) => symlinkSync(`${places.root}-2/b`, path)],
  ])("leaves %s that has its name", async (_what, puts) => {
    mkdirSync(dirname(places.command), { recursive: true });
    puts(places.command);
    const before = lstatSync(places.command).ino;
    await link(places);
    expect([nameOf(places), lstatSync(places.command).ino]).toEqual(["taken", before]);
  });

  it("fails with the place and the reason where a file is in its folder's place", async () => {
    mkdirSync(dirname(dirname(places.command)), { recursive: true });
    writeFileSync(dirname(places.command), "the person's");
    const name = nameOf(places);
    const came = await link(places).then(
      () => "linked",
      (error: unknown) => whyNot(error, places),
    );
    const why = `${places.command} can't be written: a file is where a folder has to be.`;
    expect([name, came]).toEqual(["free", why]);
  });

  it("fails with the place and the reason where its folder can't be looked into", async () => {
    const folder = dirname(places.command);
    mkdirSync(folder, { recursive: true });
    chmodSync(folder, 0);
    const name = nameOf(places);
    const came = await link(places).then(
      () => "linked",
      (error: unknown) => whyNot(error, places),
    );
    // Else it can't be cleared away.
    chmodSync(folder, 0o755);
    expect([name, came]).toEqual([
      "free",
      `${places.command} can't be written: you may not write there.`,
    ]);
  });

  it("fails with the place and the reason where its folder may not be written", async () => {
    const folder = dirname(places.command);
    mkdirSync(folder, { recursive: true });
    chmodSync(folder, 0o555);
    const came = await link(places).then(
      () => "linked",
      (error: unknown) => whyNot(error, places),
    );
    chmodSync(folder, 0o755);
    expect(came).toBe(`${places.command} can't be written: you may not write there.`);
  });

  it("isn't there until it is asked for", async () => {
    await put(carried("a"), places, V);
    await turnTo(places, V);
    expect([nameOf(places), existsSync(places.command)]).toEqual(["free", false]);
  });
});

const failed = (code: string, path?: string) => Object.assign(new Error("as is"), { code, path });

describe("why it couldn't be done", () => {
  it("names the place and what is wrong with it", () => {
    expect([
      whyNot(failed("EACCES", "/h/.local/share/bazhen-app"), places),
      whyNot(failed("ENOSPC"), places),
      whyNot(failed("ENOTDIR", "/h/.local/share/bazhen-app"), places),
      whyNot(failed("EIO"), places),
    ]).toEqual([
      "/h/.local/share/bazhen-app can't be written: you may not write there.",
      `${places.root} can't be written: the disk is full.`,
      "/h/.local/share/bazhen-app can't be written: a file is where a folder has to be.",
      "as is",
    ]);
  });
});
