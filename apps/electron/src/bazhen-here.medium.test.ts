import {
  chmodSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  readdirSync,
  realpathSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { bazhenHere } from "./bazhen-here.ts";
import { FILES } from "./programs.ts";

let home = "";
beforeEach(() => {
  home = realpathSync(mkdtempSync(join(tmpdir(), "bazhen-here-")));
});
afterEach(() => {
  rmSync(home, { recursive: true, force: true });
});

const root = () => join(home, ".local/share/bazhen-app");
const command = () => join(home, ".local/bin/bazhen");
const none = () => undefined;

/** An app whose `bazhen` says it is `version`, and writes down by which path it was started. */
function app(version: string) {
  const resources = join(home, `app-${version}`);
  mkdirSync(join(resources, "bazhen"), { recursive: true });
  for (const name of FILES) {
    writeFileSync(join(resources, "bazhen", name), name);
    chmodSync(join(resources, "bazhen", name), 0o755);
  }
  writeFileSync(
    join(resources, "bazhen", "bazhen"),
    `#!/bin/sh
[ "$1" = --version ] && { echo "bazhen ${version}"; exit 0; }
echo "$0" >> "${home}/ran"
echo '{"socket": "/run/bazhen.sock"}'
`,
  );
  return bazhenHere(home, resources);
}

describe("Bazhen on this computer", () => {
  it("is put there from the app, and found again by an app that brings none", async () => {
    const first = app("0.1.0");
    const before = [first.installed(), first.carries()];
    const bazhen = await first.setUp(false);
    const later = bazhenHere(home, join(home, "nowhere"));
    expect(before).toEqual([null, true]);
    expect([bazhen, later.installed(), later.carries()]).toEqual([
      join(root(), "0.1.0/bazhen"),
      join(root(), "0.1.0/bazhen"),
      false,
    ]);
    expect(existsSync(command())).toBe(false);
  });

  it("has its command where that is wanted", async () => {
    await app("0.1.0").setUp(true);
    expect(existsSync(command())).toBe(true);
    expect(readFileSync(command(), "utf8")).toContain("bazhen 0.1.0");
  });

  it("is started from its version's own folder, never by the link to the one in use", async () => {
    await app("0.1.0").setUp(false);
    const here = app("0.2.0");
    await here.setUp(true);
    const came = await here.start(String(here.installed()), none);
    expect(came).toMatchObject({ kind: "runs", socket: "/run/bazhen.sock" });
    expect(readFileSync(join(home, "ran"), "utf8")).toBe(`${root()}/0.2.0/bazhen\n`);
  });

  it("is rid of what a set-up left behind as it is started", async () => {
    const here = app("0.1.0");
    const bazhen = await here.setUp(false);
    mkdirSync(join(root(), "0.1.0.old"));
    await here.start(bazhen, none);
    await vi.waitFor(() => expect(readdirSync(root()).toSorted()).toEqual(["0.1.0", "current"]));
  });
});
