import { existsSync, mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { writeFile } from "./files.ts";
import { installOnMac, removeFromMac } from "./mac.ts";
import { filesIn, madeUpParts } from "./parts.fixture.ts";

let home = "";
beforeEach(() => {
  home = mkdtempSync(join(tmpdir(), "bazhen-install-"));
});
afterEach(() => rmSync(home, { recursive: true, force: true }));

describe("installOnMac", () => {
  it("makes a bundle with the app in it, names it, and signs it last", () => {
    const ran: string[] = [];
    const applications = join(home, "Applications");
    const parts = madeUpParts(home);
    const contents = join(parts.electron, "Electron.app", "Contents");
    writeFile(join(contents, "Info.plist"), "Electron's");
    writeFile(join(contents, "Resources", "default_app.asar"), "a sample");
    const bundle = installOnMac(parts, applications, (program, args) => {
      ran.push([program, ...args.filter((arg) => !arg.startsWith(home))].join(" "));
    });
    expect(filesIn(bundle)).toEqual([
      "Contents/Info.plist",
      "Contents/Resources/app/Geist-OFL.txt",
      "Contents/Resources/app/Geist-Variable.woff2",
      "Contents/Resources/app/dist/main.js",
      "Contents/Resources/app/package.json",
      "Contents/Resources/bazhen.icns",
    ]);
    expect(ran).toEqual([
      "plutil -replace CFBundleDisplayName -string Bazhen",
      "plutil -replace CFBundleIdentifier -string io.github.bazhen.app",
      "plutil -replace CFBundleName -string Bazhen",
      "plutil -replace CFBundleIconFile -string bazhen.icns",
      "codesign --force --deep --sign -",
    ]);
    removeFromMac(applications);
    expect(existsSync(bundle)).toBe(false);
  });
});
