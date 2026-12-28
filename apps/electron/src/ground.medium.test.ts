import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { groundIn } from "./ground.ts";
import { LOOK } from "./look.ts";

let dir = "";
let file = "";
beforeEach(() => {
  dir = mkdtempSync(join(tmpdir(), "bazhen-ground-"));
  file = join(dir, "ground.json");
});
afterEach(() => {
  rmSync(dir, { recursive: true, force: true });
  vi.restoreAllMocks();
});

describe("the window's ground", () => {
  it("is Bazhen's own until a page says one", () => {
    const ground = groundIn(file);
    expect([ground.opening("light"), ground.opening("dark")]).toEqual([
      LOOK.light.bg,
      LOOK.dark.bg,
    ]);
  });

  it("is the page's, and at the next start its last on a system as light or dark", () => {
    const ground = groundIn(file);
    const said = [ground.said("#f9f5d7", "light"), ground.said("#1d2021", "dark")];
    const next = groundIn(file);
    expect([said, next.opening("light"), next.opening("dark")]).toEqual([
      ["#f9f5d7", "#1d2021"],
      "#f9f5d7",
      "#1d2021",
    ]);
  });

  it("is Bazhen's own while a notice is shown, and the page's again at the next start", () => {
    const ground = groundIn(file);
    ground.said("#1d2021", "dark");
    expect([ground.said(null, "dark"), groundIn(file).opening("dark")]).toEqual([
      LOOK.dark.bg,
      "#1d2021",
    ]);
  });

  it.each(["{", "null", '{"dark":"url(x)"}', '{"dark":7}'])(
    "is Bazhen's own where what is kept is %s",
    (text) => {
      writeFileSync(file, text);
      expect(groundIn(file).opening("dark")).toBe(LOOK.dark.bg);
    },
  );

  it("is the page's too where it can't be kept, and says so", () => {
    const error = vi.spyOn(console, "error").mockImplementation(() => undefined);
    const ground = groundIn(join(dir, "none", "ground.json"));
    expect([ground.said("#1d2021", "dark"), error.mock.calls.length]).toEqual(["#1d2021", 1]);
  });

  it("is written only when it changes", () => {
    const ground = groundIn(file);
    ground.said("#1d2021", "dark");
    writeFileSync(file, "untouched");
    ground.said("#1d2021", "dark");
    expect(readFileSync(file, "utf8")).toBe("untouched");
  });
});
