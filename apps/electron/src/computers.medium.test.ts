import {
  mkdirSync,
  mkdtempSync,
  readFileSync,
  readdirSync,
  rmSync,
  statSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { type Kept, computersIn } from "./computers.ts";

let dir = "";
let file = "";
beforeEach(() => {
  dir = mkdtempSync(join(tmpdir(), "bazhen-computers-"));
  file = join(dir, "computers.json");
});
afterEach(() => {
  rmSync(dir, { recursive: true, force: true });
});

const BOX: Kept = {
  destination: "me@box",
  daemonId: `host_${"1".repeat(32)}`,
  port: 7900,
  appId: "a".repeat(32),
  name: "dev box",
  door: 20_001,
};
const MAC: Kept = { ...BOX, destination: "mac", daemonId: `host_${"2".repeat(32)}`, name: "Mac" };

describe("the other computers", () => {
  it("are there again at the next start, in their order, for this person alone", () => {
    const first = computersIn(file);
    first.keep(BOX);
    first.keep(MAC);
    first.keep({ ...BOX, port: 7955 });
    expect(computersIn(file).all()).toEqual([{ ...BOX, port: 7955 }, MAC]);
    expect(statSync(file).mode & 0o777).toBe(0o600);
    computersIn(file).forget(BOX.daemonId);
    expect(computersIn(file).all()).toEqual([MAC]);
  });

  it("are in the order they were moved to, at the next start too", () => {
    const first = computersIn(file);
    first.keep(BOX);
    first.keep(MAC);
    first.move(MAC.daemonId, 0);
    expect(first.all()).toEqual([MAC, BOX]);
    expect(computersIn(file).all()).toEqual([MAC, BOX]);
  });

  it("are none where nothing is kept, or nothing of use", () => {
    const none = computersIn(file).all();
    writeFileSync(file, "{ not JSON");
    expect([none, computersIn(file).all()]).toEqual([[], []]);
  });

  it.each([
    ["an option for a destination", { destination: "-oProxyCommand=true" }],
    ["an id that leads elsewhere", { daemonId: "../../etc" }],
    ["an app id of another kind", { appId: "A" }],
    ["no name", { name: " " }],
    ["a port in words", { port: "7900" }],
    ["a port past the last", { door: 65_536 }],
  ])("leave out one with %s, and keep the rest", (_what, wrong) => {
    writeFileSync(file, JSON.stringify([{ ...BOX, ...wrong }, null, 7, MAC]));
    expect(computersIn(file).all()).toEqual([MAC]);
  });

  it.each([
    ["is cut short", `[${JSON.stringify(MAC)}, {"dest`, []],
    ["has one that is of no use", JSON.stringify([MAC, 7]), [MAC]],
  ])("set the file aside before the first change where it %s", (_what, broken, rest) => {
    writeFileSync(`${file}.unread`, "an older one");
    writeFileSync(file, broken);
    const computers = computersIn(file);
    expect(readdirSync(dir)).toHaveLength(2);
    computers.keep(BOX);
    computers.forget(BOX.daemonId);
    expect(computersIn(file).all()).toEqual(rest);
    expect(readdirSync(dir).toSorted()).toEqual([
      "computers.json",
      "computers.json.unread",
      "computers.json.unread-2",
    ]);
    expect(readFileSync(`${file}.unread-2`, "utf8")).toBe(broken);
  });

  it("go on as they are now where they can't be written", () => {
    const computers = computersIn(file);
    computers.keep(MAC);
    mkdirSync(`${file}.new`);
    computers.keep(BOX);
    expect(computers.all()).toEqual([MAC, BOX]);
    expect(computersIn(file).all()).toEqual([MAC]);
  });

  it("hold only what the app needs to come back", () => {
    computersIn(file).keep(BOX);
    const [kept] = JSON.parse(readFileSync(file, "utf8"));
    expect(Object.keys(kept).toSorted()).toEqual(Object.keys(BOX).toSorted());
  });
});
