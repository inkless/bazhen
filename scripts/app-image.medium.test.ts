import {
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  readlinkSync,
  rmSync,
  statSync,
  symlinkSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { afterEach, beforeEach, expect, it } from "vitest";
import { layOut } from "./app-image.ts";

let folder = "";
beforeEach(() => {
  folder = mkdtempSync(join(tmpdir(), "app-image-"));
  mkdirSync(join(folder, "app"));
  writeFileSync(join(folder, "app/bazhen-desktop"), "the app");
  symlinkSync("bazhen-desktop", join(folder, "app/link"));
  layOut(join(folder, "app"), join(folder, "stage"));
});
afterEach(() => rmSync(folder, { recursive: true }));

it("starts the app by our own script, which doesn't give up Chromium's sandbox", () => {
  const start = join(folder, "stage/AppRun");
  expect(statSync(start).mode & 0o777).toBe(0o755);
  expect(readFileSync(start, "utf8")).toContain('exec "$app" "$@"');
  expect(readFileSync(start, "utf8")).not.toContain("no-sandbox");
});

it("holds the app as it is, its links too, with an entry, an icon and the runtime's licences", () => {
  const stage = join(folder, "stage");
  expect(readFileSync(join(stage, "bazhen-desktop"), "utf8")).toBe("the app");
  expect(readlinkSync(join(stage, "link"))).toBe("bazhen-desktop");
  expect(readFileSync(join(stage, "io.github.bazhen.app.desktop"), "utf8")).toContain(
    'Exec="AppRun"',
  );
  expect(existsSync(join(stage, ".DirIcon"))).toBe(true);
  expect(existsSync(join(stage, "licences-appimage/libfuse-3.15.0.txt"))).toBe(true);
});
