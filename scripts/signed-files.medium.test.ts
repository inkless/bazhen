import { chmodSync, mkdirSync, mkdtempSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { expect, it, onTestFinished } from "vitest";
import { changes } from "./signed-files.ts";

/** A Mac's program of 16 bytes of `code`, with `signature` at its end. */
function program(signature: string, code: string): Buffer {
  const head = Buffer.alloc(48);
  for (const [at, number] of [
    [0, 0xfeedfacf],
    [16, 1],
    [32, 0x1d],
    [36, 16],
    [40, 48 + code.length],
    [44, signature.length],
  ] as const) {
    head.writeUInt32LE(number, at);
  }
  return Buffer.concat([head, Buffer.from(code), Buffer.from(signature)]);
}

/** A new folder with an app in it, signed by `who`. */
function signedBy(who: string, code = "what it does"): string {
  const folder = mkdtempSync(join(tmpdir(), "signed-files-"));
  onTestFinished(() => rmSync(folder, { recursive: true }));
  for (const [path, data] of [
    ["Bazhen.app/Contents/MacOS/Bazhen", program(who, code)],
    ["Bazhen.app/Contents/_CodeSignature/CodeResources", who],
    ["Bazhen.app/Contents/Resources/app.asar", "the app's code"],
    [".DS_Store", "the window"],
  ] as const) {
    mkdirSync(dirname(join(folder, path)), { recursive: true });
    writeFileSync(join(folder, path), data);
  }
  symlinkSync("/Applications", join(folder, "Applications"));
  return folder;
}

it("sees no change in who signed an app, unless that counts too", () => {
  const [built, signed] = [signedBy("no one"), signedBy("Zoë Quarrystone")];
  writeFileSync(join(signed, "Bazhen.app/Contents/CodeResources"), "Apple's ticket");
  expect(changes(built, signed)).toEqual([]);
  expect(changes(built, signed, true)).toEqual([
    "Bazhen.app/Contents/CodeResources",
    "Bazhen.app/Contents/MacOS/Bazhen",
    "Bazhen.app/Contents/_CodeSignature/CodeResources",
  ]);
});

it("names each file that isn't what was built", () => {
  const [built, signed] = [signedBy("no one"), signedBy("no one", "what else it does")];
  writeFileSync(join(signed, "Bazhen.app/Contents/Resources/more"), "");
  chmodSync(join(signed, "Bazhen.app/Contents/Resources/app.asar"), 0o666);
  rmSync(join(signed, ".DS_Store"));
  rmSync(join(signed, "Applications"));
  symlinkSync("/tmp", join(signed, "Applications"));
  expect(changes(built, signed)).toEqual([
    ".DS_Store",
    "Applications",
    "Bazhen.app/Contents/MacOS/Bazhen",
    "Bazhen.app/Contents/Resources/app.asar",
    "Bazhen.app/Contents/Resources/more",
  ]);
});
