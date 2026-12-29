import { existsSync, mkdtempSync, readFileSync, rmSync, statSync, utimesSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { writeFile } from "./files.ts";
import { filesIn, madeUpParts } from "./parts.fixture.ts";
import { installOnLinux, removeFromLinux } from "./linux.ts";

let home = "";
beforeEach(() => {
  home = mkdtempSync(join(tmpdir(), "bazhen-install-"));
});
afterEach(() => rmSync(home, { recursive: true, force: true }));

describe("installOnLinux", () => {
  it("puts the program with the app in it, its icon and its launcher entry in the data folder", () => {
    const { share, ...from } = madeUpParts(home);
    const entry = installOnLinux(from, share);
    expect(filesIn(share)).toEqual([
      "applications/io.github.bazhen.app.desktop",
      "bazhen-desktop/bazhen-desktop",
      "bazhen-desktop/link",
      "bazhen-desktop/resources/app/Geist-OFL.txt",
      "bazhen-desktop/resources/app/Geist-Variable.woff2",
      "bazhen-desktop/resources/app/dist/main.js",
      "bazhen-desktop/resources/app/package.json",
      "icons/hicolor/scalable/apps/io.github.bazhen.app.svg",
    ]);
    const program = join(share, "bazhen-desktop", "bazhen-desktop");
    expect(readFileSync(entry, "utf8")).toContain(`Exec="${program}"`);
    expect(statSync(program).mode & 0o111).toBe(0o111);
    const manifest = readFileSync(join(share, "bazhen-desktop/resources/app/package.json"), "utf8");
    expect(JSON.parse(manifest)).toEqual({ name: "app", main: "dist/main.js", type: "module" });
  });

  it("puts a new build in the old one's place, and leaves nothing of the old", () => {
    const { share, ...from } = madeUpParts(home);
    installOnLinux(from, share);
    const before = filesIn(share);
    writeFile(join(share, "bazhen-desktop", "gone"), "of an older program");
    installOnLinux(from, share);
    expect(filesIn(share)).toEqual(before);
  });

  it("marks the icon theme as changed, by which GTK knows that its own list of icons is old", () => {
    const { share, ...from } = madeUpParts(home);
    installOnLinux(from, share);
    const theme = join(share, "icons", "hicolor");
    utimesSync(theme, 0, 0);
    installOnLinux(from, share);
    expect(statSync(theme).mtimeMs).toBeGreaterThan(0);
  });

  it("keeps the app that is there when a new one can't be made", () => {
    const { share, ...from } = madeUpParts(home);
    installOnLinux(from, share);
    expect(() => installOnLinux({ ...from, electron: join(home, "none") }, share)).toThrow("none");
    expect(existsSync(join(share, "bazhen-desktop", "bazhen-desktop"))).toBe(true);
  });
});

describe("removeFromLinux", () => {
  it("takes away what was installed and nothing beside it, and is no trouble twice", () => {
    const { share, ...from } = madeUpParts(home);
    writeFile(join(share, "applications", "other.desktop"), "another app's");
    installOnLinux(from, share);
    removeFromLinux(share);
    removeFromLinux(share);
    expect(filesIn(share)).toEqual(["applications/other.desktop"]);
  });
});
