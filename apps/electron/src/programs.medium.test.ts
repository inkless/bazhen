import {
  chmodSync,
  mkdirSync,
  mkdtempSync,
  realpathSync,
  rmSync,
  symlinkSync,
  writeFileSync,
} from "node:fs";
import { createHash } from "node:crypto";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import {
  FILES,
  type Places,
  installedIn,
  isDamaged,
  isTaken,
  isWhole,
  placesIn,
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

/** Has all of an install be in the folder of `version`, and gives that. */
function put(version: string): string {
  const folder = join(places.root, version);
  mkdirSync(folder, { recursive: true });
  for (const name of FILES) {
    writeFileSync(join(folder, name), name);
    chmodSync(join(folder, name), name.startsWith("bazhen") ? 0o755 : 0o644);
  }
  return folder;
}

function turnTo(version: string): void {
  rmSync(join(places.root, "current"), { force: true });
  symlinkSync(version, join(places.root, "current"));
}

describe("the version in use", () => {
  it("is a folder of its own, whichever way the link to it leads later", () => {
    const folders = [put("0.1.0"), put("0.2.0")];
    turnTo("0.1.0");
    const first = installedIn(places);
    turnTo("0.2.0");
    expect([first, installedIn(places)]).toEqual(folders);
  });

  it("is none where nothing is there, or a file is missing", () => {
    const before = installedIn(places);
    const folder = put("0.1.0");
    const unturned = installedIn(places);
    turnTo("0.1.0");
    rmSync(join(folder, "bazhen-holder"));
    expect([before, unturned, installedIn(places)]).toEqual([null, null, null]);
  });

  it("is whole only with programs that can be run", () => {
    const folder = put("0.1.0");
    const before = isWhole(folder);
    chmodSync(join(folder, "bazhen-hook"), 0o644);
    expect([before, isWhole(folder)]).toEqual([true, false]);
  });
});

/** As `put`, with what `bazhen install` writes down of the files. */
function putDown(version: string): string {
  const folder = put(version);
  const files = Object.fromEntries(
    FILES.filter((name) => name !== "install.json").map((name) => [
      name,
      createHash("sha256").update(name).digest("hex"),
    ]),
  );
  writeFileSync(join(folder, "install.json"), JSON.stringify({ by: "bazhen", files }));
  return folder;
}

describe("a damaged install", () => {
  it("is one of which a file was changed, is missing or can't be run, or that says nothing of them", async () => {
    const folders = ["0.1.0", "0.2.0", "0.3.0", "0.4.0", "0.5.0"].map(putDown);
    const [, changed = "", missing = "", still = "", silent = ""] = folders;
    writeFileSync(join(changed, "bazhen-daemon"), "");
    rmSync(join(missing, "licences.txt"));
    chmodSync(join(still, "bazhen-hook"), 0o644);
    writeFileSync(join(silent, "install.json"), "");
    expect(await Promise.all(folders.map(isDamaged))).toEqual([false, true, true, true, true]);
  });
});

describe("the name of the command", () => {
  it("is taken by all but a link into this install", () => {
    const before = isTaken(places);
    mkdirSync(dirname(places.command), { recursive: true });
    const linkedTo = (to: string) => {
      rmSync(places.command, { force: true });
      symlinkSync(to, places.command);
      return isTaken(places);
    };
    const ours = ["../share/bazhen-versions/0.0.9/bazhen", join(places.root, "current/bazhen")];
    const others = ["/opt/bazhen", `${places.root}-2/bazhen`];
    expect([before, ...ours.map(linkedTo)]).toEqual([false, false, false]);
    expect(others.map(linkedTo)).toEqual([true, true]);
    rmSync(places.command);
    writeFileSync(places.command, "another");
    expect(isTaken(places)).toBe(true);
  });
});
