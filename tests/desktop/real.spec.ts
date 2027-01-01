import { execFileSync, spawn, spawnSync } from "node:child_process";
import { once } from "node:events";
import {
  chmodSync,
  copyFileSync,
  existsSync,
  mkdirSync,
  readFileSync,
  readdirSync,
  readlinkSync,
  writeFileSync,
} from "node:fs";
import { join, relative } from "node:path";
import { fileURLToPath } from "node:url";
import type { Locator, Page } from "@playwright/test";
import {
  BAR,
  type Desktop,
  type Launcher,
  barAt,
  barInSight,
  hasBar,
  expect,
  quit,
  test as desktopTest,
} from "./desktop.ts";

/** The release builds that `make test-desktop` makes first: a Bazhen that carries its page, as installs do. */
const ROOT = fileURLToPath(new URL("../../", import.meta.url));
const PROGRAMS: Readonly<Record<string, string>> = {
  bazhen: "target/release/bazhen",
  "bazhen-daemon": "target/release/bazhen-daemon",
  "bazhen-hook": "target/release/bazhen-hook",
  "bazhen-holder": "target/release-holder/bazhen-holder",
};

/** What an agent runs in place of Claude Code: it writes down the environment and the files it has. */
const CLAUDE = `#!/bin/sh
case "\${1-}" in --version) echo "2.1.400 (Claude Code)"; exit 0 ;; esac
ls -l /proc/$$/fd > "$HOME/agent-files"
env > "$HOME/agent-env.new" && mv "$HOME/agent-env.new" "$HOME/agent-env"
exec sleep 600
`;

/** Where the link at `path` leads; nowhere once what it was of has ended. */
function leadsTo(path: string): string {
  try {
    return readlinkSync(path);
  } catch {
    return "";
  }
}

/** What runs from the folder `home`. */
const programsIn = (home: string) =>
  readdirSync("/proc")
    .filter((pid) => /^\d+$/.test(pid))
    .map((pid) => ({ pid, exe: leadsTo(`/proc/${pid}/exe`) }))
    .filter(({ exe }) => exe.startsWith(`${home}/`));
const isApps = ({ exe }: { exe: string }) => exe.includes("/bazhen-desktop/");
/** The programs of Bazhen that run from the folder `home`, or from the copies a daemon made there. */
const running = (home: string, name = "") =>
  programsIn(home)
    .filter((program) => !isApps(program))
    .filter(({ exe }) => /\/bazhen[^/]*( \(deleted\))?$/.test(exe) && exe.includes(name));

/** All that `programs` have open; nothing of one that ended meanwhile. */
const openIn = (programs: { pid: string }[]) =>
  programs.flatMap(({ pid }) => {
    try {
      return readdirSync(`/proc/${pid}/fd`).map((fd) => leadsTo(`/proc/${pid}/fd/${fd}`));
    } catch {
      return [];
    }
  });
/** The sockets and pipes the app has open now, each by the number that no other has. */
const theAppsLines = (home: string) =>
  openIn(programsIn(home).filter(isApps)).filter((open) => /^(socket|pipe):\[\d+\]$/.test(open));
/** Those of `files`, each a path or a line that holds one, that are the app's: `lines`, or a file of its own. */
const theAppsFiles = (files: string[], lines: string[]) =>
  files.filter(
    (file) =>
      /\/config\/Bazhen\/|\/bazhen-desktop\//.test(file) ||
      lines.some((line) => file.includes(line)),
  );

// Where nothing listens: an install of a release's version would ask GitHub for a newer one.
const HTTPS_PROXY = "http://127.0.0.1:9";

/** The person at this computer, whose app brings Bazhen's own programs along. */
class Person {
  readonly home: string;
  readonly #desktop: Launcher;

  constructor(desktop: Launcher) {
    this.#desktop = desktop;
    this.home = desktop.home;
    // As a login makes it.
    chmodSync(join(this.home, "run"), 0o700);
    chmodSync(join(this.home, "run/bazhen"), 0o700);
    writeFileSync(join(this.home, "bin/claude"), CLAUDE);
    chmodSync(join(this.home, "bin/claude"), 0o755);
    this.logsIn("");
  }

  /** Has their login files end with `lines`. */
  logsIn(lines: string): void {
    const path = `PATH="${this.home}/.local/bin:${this.home}/bin:$PATH"\nexport PATH\nexport HTTPS_PROXY=${HTTPS_PROXY}\n`;
    for (const file of [".bash_profile", ".bashrc"]) {
      writeFileSync(join(this.home, file), path + lines);
    }
  }

  #put(folder: string) {
    mkdirSync(folder, { recursive: true });
    for (const [name, built] of Object.entries(PROGRAMS)) {
      copyFileSync(join(ROOT, built), join(folder, name));
      chmodSync(join(folder, name), 0o755);
    }
    writeFileSync(join(folder, "install.json"), '{"by":"archive"}\n');
    writeFileSync(join(folder, "licences.txt"), "Licences\n");
  }

  /** Installs the app with the programs in it, and gives its own. */
  installsTheApp(): string {
    const app = join(this.#desktop.installer("install"), "bazhen-desktop");
    this.#put(join(app, "resources/bazhen"));
    return join(app, "bazhen-desktop");
  }

  /** What they get for `bazhen` in a terminal of theirs. */
  bazhen(...args: string[]) {
    const { status, stdout, stderr } = spawnSync(this.#command, [...args], {
      cwd: this.home,
      encoding: "utf8",
      env: this.#env,
    });
    return { status, said: stdout + stderr, stdout };
  }

  /** Has them start it there while the test goes on, and gives how that ended. */
  async starts(): Promise<unknown> {
    const [code] = await once(
      spawn(this.#command, ["start"], { cwd: this.home, env: this.#env, stdio: "inherit" }),
      "exit",
    );
    return code;
  }

  get #command() {
    return join(this.home, ".local/bin/bazhen");
  }

  /** What a terminal of theirs has. */
  get #env() {
    return {
      HOME: this.home,
      HTTPS_PROXY,
      LANG: "C.UTF-8",
      PATH: `${this.home}/bin:/usr/local/bin:/usr/bin:/bin`,
      SHELL: "/bin/bash",
      TERM: "xterm-256color",
      XDG_CONFIG_HOME: join(this.home, "config"),
      XDG_RUNTIME_DIR: join(this.home, "run"),
    };
  }

  /** Has them end all that they started: what a terminal holds outlives a stop of Bazhen. */
  async leaves(): Promise<void> {
    if (!existsSync(this.#command)) return;
    for (const [kind, list] of Object.entries(this.#open())) {
      for (const { id } of list) {
        const closed = this.bazhen(kind, "close", id, "--confirm-busy");
        expect(closed, closed.said).toMatchObject({ status: 0 });
      }
    }
    this.bazhen("stop");
    await expect.poll(() => running(this.home), { timeout: 20_000 }).toEqual([]);
  }

  /** The agents and shells of a Bazhen that runs; none where it doesn't. */
  #open(): Record<"agents" | "shells", { id: string }[]> {
    if (this.bazhen("status").status !== 0) return { agents: [], shells: [] };
    const { agents } = JSON.parse(this.bazhen("agents", "--json").stdout);
    return { agents, shells: JSON.parse(this.bazhen("shells", "--json").stdout) };
  }
}

const test = desktopTest.extend<{ person: Person }>({
  person: async ({ desktop }, use) => {
    const person = new Person(desktop);
    await use(person);
    await person.leaves();
  },
});
test.describe.configure({ timeout: 120_000 });

const says = (page: Page, name: string, timeout = 60_000) =>
  expect(page.getByRole("heading", { name, exact: true })).toBeVisible({ timeout });
const press = (page: Page, name: string) => page.getByRole("link", { name, exact: true }).click();
const isBazhens = (page: Page) =>
  expect(page).toHaveURL(/^http:\/\/127\.0\.0\.1:\d+\//, { timeout: 60_000 });
const isUp = (person: Person) => () => person.bazhen("status").status;

/** Those of `variables` that only the app has. */
const theApps = (variables: string[]) =>
  variables.filter((name) => /^(ELECTRON_|CHROME_DESKTOP|FC_FONTATIONS|NO_AT_BRIDGE)/.test(name));

test("@real sets up a Bazhen that works, and that stays as the app is taken away", async ({
  desktop,
  person,
}) => {
  const { app, page } = await desktop.launch(undefined, person.installsTheApp());
  await press(page, "Set up");
  await isBazhens(page);
  await says(page, "Welcome to Bazhen");
  const version = execFileSync(join(ROOT, "target/release/bazhen"), ["--version"], {
    encoding: "utf8",
  });
  expect(person.bazhen("--version").stdout).toBe(version);

  const ofTheApp = theApps(await app.evaluate(() => Object.keys(process.env)));
  expect(ofTheApp).not.toEqual([]);

  const lines = theAppsLines(person.home);
  expect(lines.filter((line) => line.startsWith("socket:"))).not.toEqual([]);
  const files = openIn(running(person.home));
  expect(files).not.toEqual([]);
  expect(theAppsFiles(files, lines)).toEqual([]);

  await quit(app);
  desktop.installer("remove");
  const opened = person.bazhen("shells", "open", "--json");
  expect(opened, opened.said).toMatchObject({ status: 0 });
  const launched = person.bazhen("agents", "launch", "claude-code", "--name", "tried");
  expect(launched, launched.said).toMatchObject({ status: 0 });
  const given = join(person.home, "agent-env");
  await expect.poll(() => existsSync(given), { timeout: 30_000 }).toBe(true);
  const agents = readFileSync(given, "utf8").split("\n");
  expect(agents).toContain(`HOME=${person.home}`);
  expect(theApps(agents)).toEqual([]);
  expect(agents).not.toContain("DBUS_SESSION_BUS_ADDRESS=disabled:");
  const its = readFileSync(join(person.home, "agent-files"), "utf8").split("\n");
  expect(theAppsFiles(its, lines)).toEqual([]);

  const doctor = person.bazhen("doctor");
  expect(doctor, doctor.said).toMatchObject({ status: 0 });
  // No host of this suite keeps terminals apart by systemd, or has Codex.
  const warnings = doctor.said.split("\n").filter((line) => line.includes("warning:"));
  expect(warnings.filter((line) => !/warning: (Codex |one terminal's )/.test(line))).toEqual([]);
});

test("@real opened as Bazhen is started elsewhere, shows the one that runs", async ({
  desktop,
  person,
}) => {
  const program = person.installsTheApp();
  const first = await desktop.launch(undefined, program);
  await press(first.page, "Set up");
  await isBazhens(first.page);
  await quit(first.app);
  const stopped = person.bazhen("stop");
  expect(stopped, stopped.said).toMatchObject({ status: 0 });

  const [second, code] = await Promise.all([desktop.launch(undefined, program), person.starts()]);
  await isBazhens(second.page);
  expect(code).toBe(0);
  expect(running(person.home, "bazhen-daemon")).toHaveLength(1);
});

test("@real pressed to start as Bazhen is started elsewhere, shows the one that runs", async ({
  desktop,
  person,
}) => {
  const { page } = await desktop.launch(undefined, person.installsTheApp());
  await press(page, "Set up");
  await isBazhens(page);
  const stopped = person.bazhen("stop");
  expect(stopped, stopped.said).toMatchObject({ status: 0 });
  await says(page, "Bazhen isn't running on this computer.");

  const [, code] = await Promise.all([press(page, "Start Bazhen"), person.starts()]);
  await isBazhens(page);
  expect(code).toBe(0);
  expect(running(person.home, "bazhen-daemon")).toHaveLength(1);
});

test("@real says the reason of a start that Bazhen refuses", async ({ desktop, person }) => {
  person.logsIn("export BAZHEN_HOME=rel\n");
  const { page } = await desktop.launch(undefined, person.installsTheApp());
  await press(page, "Set up");
  await says(page, "Bazhen didn't start.");
  const said = page.getByRole("group", { name: "What it said" });
  await expect(said).toContainText("BAZHEN_HOME must be an absolute path, not rel");
});

test("@real says that a login shell hangs, and runs all the same once the app is quit", async ({
  desktop,
  person,
}) => {
  person.logsIn("sleep 60\n");
  const program = person.installsTheApp();
  const first = await desktop.launch(undefined, program);
  await press(first.page, "Set up");
  await says(first.page, "Starting Bazhen…");
  await expect(first.page.getByText("Your login shell is asked")).toBeVisible();
  // While its shell is waited for: nobody hears the start from here on.
  await quit(first.app);
  await expect.poll(isUp(person), { timeout: 60_000 }).toBe(0);
  person.bazhen("stop");

  const { page } = await desktop.launch(undefined, program);
  await says(page, "Bazhen runs, but your login shell gave no answer.");
  const said = page.getByRole("group", { name: "What it said" });
  await expect(said).toContainText("gave no environment");
  await press(page, "Open Bazhen");
  await isBazhens(page);
});

/** Two files with the word twice, which Bazhen's page draws in itself and in a closed frame. */
const FILES: Readonly<Record<string, string>> = {
  "plan.md": "# The plan\n\nA needle here.\n\nAnd a needle there.\n",
  "site.html": "<!doctype html><title>A site</title><p>one needle</p><p>two nee<b>dle</b>s</p>",
};
/**
 * Presses `keyCode` in the window's page, or in the bar over it, as main hears a person's press: what
 * is held goes down first, as the app then asks the page which keys it takes.
 */
async function keyed(desktop: Desktop, to: "page" | "bar", keyCode: string, ...held: Held[]) {
  const id = to === "page" ? 1 : (await barAt(desktop))?.id;
  if (id === undefined) throw new Error("there is no bar to press a key in");
  const sends = (type: "keyDown" | "char" | "keyUp", code: string, modifiers: Held[]) =>
    desktop.app.evaluate(
      ({ webContents }, sent) => webContents.fromId(sent.id)?.sendInputEvent(sent),
      {
        id,
        type,
        keyCode: code,
        modifiers,
      },
    );
  for (const [at, one] of held.entries()) await sends("keyDown", one, held.slice(0, at + 1));
  await sends("keyDown", keyCode, held);
  if (keyCode.length === 1 && held.length === 0) await sends("char", keyCode, held);
  await sends("keyUp", keyCode, held);
  for (const [at, one] of held.entries()) await sends("keyUp", one, held.slice(at + 1));
}
type Held = "control" | "shift";
const EITHER_KEY: readonly Held[][] = [["control", "shift"], ["control"]];
/** Whether the focus is in `region`, or in the frame of a web page there. */
const hasFocus = (region: Locator) =>
  region.evaluate((one) => one.contains(document.activeElement));

// Bazhen's own page and the app as they are installed, which every other test of the bar has one of.
test("@real finds words in the file that is open, in the Notebook and in Details", async ({
  desktop,
  person,
}) => {
  const shown = await desktop.launch(undefined, person.installsTheApp());
  const { app, page } = shown;
  await press(page, "Set up");
  await isBazhens(page);
  await says(page, "Welcome to Bazhen");
  const starts = ["--launch", "claude-code", "--dir", person.home];
  const about = ["--title", "A task with files", "--brief", "Two files."];
  const made = person.bazhen("tasks", "create", ...about, ...starts);
  expect(made, made.said).toMatchObject({ status: 0 });
  // Details show the files of what the agent is on, and the Notebook has them too.
  const [task] = JSON.parse(person.bazhen("tasks", "--json").stdout).tasks;
  const notebook = join(person.home, ".local/share/bazhen/notebook");
  const at = /^folder: (.+)$/m.exec(person.bazhen("tasks", "show", task.id).stdout)?.[1] ?? "";
  const folder = relative(notebook, at);
  for (const [name, text] of Object.entries(FILES))
    writeFileSync(join(notebook, folder, name), text);

  for (const place of ["/notebook", `/agents/${task.agents[0].id}/files`]) {
    for (const name of Object.keys(FILES)) {
      const { origin } = new URL(page.url());
      await page.goto(`${origin}${place}/${folder}/${name}`);
      const pane = page.getByRole("region", { name, exact: true });
      // A frame is empty for some milliseconds before its page is there, and a click in it then
      // leaves the focus on the body as the page comes.
      const drawn = name.endsWith(".html") ? pane.frameLocator("iframe") : pane;
      await expect(drawn.getByText("needle").first()).toBeVisible();
      await pane.click();
      await expect.poll(() => hasFocus(pane)).toBe(true);
      for (const held of EITHER_KEY) {
        await keyed(shown, "page", "F", ...held);
        await expect.poll(() => barInSight(shown)).toBeGreaterThan(0.9);
        const bar = app.windows().find((one) => one.url().includes(encodeURIComponent(BAR)));
        if (bar === undefined) throw new Error("the bar has no page");
        const count = bar.getByRole("status");
        await expect(bar.getByRole("textbox")).toBeFocused();
        for (const letter of "needle") await keyed(shown, "bar", letter);
        await expect(count).toHaveText("1 of 2");
        await keyed(shown, "bar", "Return");
        await expect(count).toHaveText("2 of 2");
        await keyed(shown, "bar", "Return", "shift");
        await expect(count).toHaveText("1 of 2");
        await keyed(shown, "bar", "Escape");
        await expect.poll(() => hasBar(shown)).toBe(false);
        await expect.poll(() => hasFocus(pane)).toBe(true);
      }
    }
  }
});
