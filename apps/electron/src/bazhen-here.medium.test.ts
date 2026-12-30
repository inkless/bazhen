import {
  chmodSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  realpathSync,
  rmSync,
  symlinkSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { bazhenHere } from "./bazhen-here.ts";
import { FILES } from "./programs.ts";

let home = "";
beforeEach(() => {
  home = realpathSync(mkdtempSync(join(tmpdir(), "bazhen-here-")));
});
afterEach(() => {
  rmSync(home, { recursive: true, force: true });
});

const root = () => join(home, ".local/share/bazhen-versions");
const command = () => join(home, ".local/bin/bazhen");
const none = () => undefined;

/**
 * An app whose `bazhen` is of `version`, and writes down by which path it was started. It stands in for
 * the real one's `install` too, which `crates/bazhen/tests/cli/install.rs` tests.
 */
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
[ "$1" = install ] && {
  echo "$*" >> "${home}/asked"
  [ -e "${home}/full" ] && { echo "the disk is full" >&2; exit 1; }
  mkdir -p "${root()}/${version}" "${home}/.local/bin"
  cp "$(dirname "$0")"/* "${root()}/${version}/"
  ln -sfn ${version} "${root()}/current"
  [ "$3" = --no-command ] || ln -sfn "${root()}/current/bazhen" "${command()}"
  echo '{"version": "${version}", "folder": "${root()}/${version}"}'
  exit 0
}
[ "$1" = find ] && { cat "${home}/found"; exit 0; }
echo "$0" >> "${home}/ran"
echo '{"socket": "/run/bazhen.sock"}'
`,
  );
  return bazhenHere(home, resources, version);
}

describe("Bazhen on this computer", () => {
  it("is put there from the app, and found again by an app that brings none", async () => {
    const first = app("0.1.0");
    const before = [first.installed(), first.carries()];
    const bazhen = await first.setUp(false);
    const later = bazhenHere(home, join(home, "nowhere"), "0.1.0");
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
    expect(realpathSync(command())).toBe(join(root(), "0.1.0/bazhen"));
    await app("0.1.0-beta.1").setUp(false);
    expect(readFileSync(join(home, "asked"), "utf8")).toBe(
      "install --json\ninstall --json --no-command\n",
    );
  });

  it("is started from its version's own folder, never by the link to the one in use", async () => {
    await app("0.1.0").setUp(false);
    const here = app("0.2.0");
    await here.setUp(true);
    const came = await here.start({ bazhen: String(here.installed()), path: null }, none);
    expect(came).toMatchObject({ kind: "runs", socket: "/run/bazhen.sock" });
    expect(readFileSync(join(home, "ran"), "utf8")).toBe(`${root()}/0.2.0/bazhen\n`);
  });

  it("isn't put there where its own program can't, which says why", async () => {
    writeFileSync(join(home, "full"), "");
    await expect(app("0.1.0").setUp(true)).rejects.toThrow(/^the disk is full$/);
  });
});

describe("an install of the app's own that is damaged", () => {
  it("is named with its version, and as newer only where the app is older than it", async () => {
    const before = await app("0.2.0").damaged();
    // The stand-in writes down nothing of the files it puts there, so what it puts there counts as damaged.
    await app("0.2.0").setUp(false);
    const said = await Promise.all(["0.1.0", "0.2.0", "0.3.0"].map((v) => app(v).damaged()));
    rmSync(join(root(), "0.2.0"), { recursive: true });
    said.push(await app("0.1.0").damaged());
    expect([before, ...said]).toEqual([
      null,
      { version: "0.2.0", isNewer: true },
      { version: "0.2.0", isNewer: false },
      { version: "0.2.0", isNewer: false },
      { version: "0.2.0", isNewer: true },
    ]);
  });
});

/** Has the login shell say that it runs `bazhen`. */
const says = (bazhen: string) =>
  writeFileSync(join(home, "found"), JSON.stringify({ path: "/brew/bin", bazhen }));

describe("a Bazhen that somebody else put here", () => {
  it("is what the login shell runs, wherever a link of its name leads", async () => {
    const shim = join(home, "shim");
    writeFileSync(shim, "");
    symlinkSync(shim, join(home, "bazhen"));
    says(join(home, "bazhen"));
    expect(await app("0.1.0").find()).toEqual({
      bazhen: join(home, "bazhen"),
      path: "/brew/bin",
      isSilent: false,
    });
  });

  it("is none that leads into an install of the app's own, which a set-up mends", async () => {
    const here = app("0.1.0");
    await here.setUp(true);
    rmSync(join(root(), "0.1.0/bazhen-hook"));
    says(command());
    expect([here.installed(), (await here.find()).bazhen]).toEqual([null, null]);
  });

  it("is started with the PATH of the person's terminals, and else with all the app has", async () => {
    const program = join(home, "bazhen");
    writeFileSync(program, `#!/bin/sh\necho "$PATH $HOME" > "${home}/env"\n`);
    chmodSync(program, 0o755);
    await app("0.1.0").start({ bazhen: program, path: "/brew/bin:/usr/bin" }, none);
    expect(readFileSync(join(home, "env"), "utf8")).toBe(
      `/brew/bin:/usr/bin ${String(process.env["HOME"])}\n`,
    );
  });
});

describe("the command", () => {
  it("is on the terminals' PATH however that names its folder, where the PATH is known", () => {
    const here = app("0.1.0");
    const paths = [`/bin:${home}/.local/bin/`, "~/.local/bin", "/bin:/usr/bin", null];
    expect(paths.map((path) => here.command(path))).toEqual(
      [true, true, false, null].map((isOnPath) => ({ is: "ours", isOnPath })),
    );
  });

  it("is somebody else's where a link or a file has its name", () => {
    const here = app("0.1.0");
    mkdirSync(join(home, ".local/bin"), { recursive: true });
    symlinkSync("../../src/built/bazhen", command());
    const linked = here.command(null);
    rmSync(command());
    writeFileSync(command(), "");
    expect([linked, here.command(null)]).toEqual([
      { is: "taken", leads: join(home, "src/built/bazhen") },
      { is: "taken", leads: null },
    ]);
  });
});
