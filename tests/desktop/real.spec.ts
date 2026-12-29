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
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import type { Page } from "@playwright/test";
import { type Launcher, expect, test as desktopTest } from "./desktop.ts";

/** What `make page-programs` built: a Bazhen that carries its page, as an install does. */
const BUILT = fileURLToPath(new URL("../../target", import.meta.url));
const PROGRAMS: Readonly<Record<string, string>> = {
  bazhen: "release/bazhen",
  "bazhen-daemon": "release/bazhen-daemon",
  "bazhen-hook": "release/bazhen-hook",
  "bazhen-holder": "release-holder/bazhen-holder",
};

/** What an agent runs in place of Claude Code: it keeps the environment it has. */
const CLAUDE = `#!/bin/sh
case "\${1-}" in --version) echo "2.1.400 (Claude Code)"; exit 0 ;; esac
env > "$HOME/agent-env.new" && mv "$HOME/agent-env.new" "$HOME/agent-env"
exec sleep 600
`;

/** The programs of Bazhen that run from the folder \`home\`, or from the copies a daemon made there. */
function running(home: string, name = ""): string[] {
  return readdirSync("/proc")
    .filter((pid) => /^\d+$/.test(pid))
    .map((pid) => {
      try {
        return readlinkSync(`/proc/${pid}/exe`);
      } catch {
        // It ended meanwhile.
        return "";
      }
    })
    .filter((exe) => exe.startsWith(`${home}/`) && /\/bazhen[^/]*( \(deleted\))?$/.test(exe))
    .filter((exe) => exe.includes(name));
}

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
    const path = `PATH="${this.home}/.local/bin:${this.home}/bin:$PATH"\nexport PATH\n`;
    for (const file of [".bash_profile", ".bashrc"]) {
      writeFileSync(join(this.home, file), path + lines);
    }
  }

  #put(folder: string) {
    mkdirSync(folder, { recursive: true });
    for (const [name, built] of Object.entries(PROGRAMS)) {
      copyFileSync(join(BUILT, built), join(folder, name));
      chmodSync(join(folder, name), 0o755);
    }
    writeFileSync(join(folder, "install.json"), '{"by":"app"}\n');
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
      LANG: "C.UTF-8",
      PATH: `${this.home}/bin:/usr/local/bin:/usr/bin:/bin`,
      SHELL: "/bin/bash",
      TERM: "xterm-256color",
      XDG_CONFIG_HOME: join(this.home, "config"),
      XDG_RUNTIME_DIR: join(this.home, "run"),
    };
  }

  /** Ends all that they started. */
  async leaves(): Promise<void> {
    if (!existsSync(this.#command)) return;
    this.bazhen("agents", "close", "tried", "--confirm-busy");
    for (const [, id = ""] of this.bazhen("shells", "--json").stdout.matchAll(
      /"terminalId": *"([^"]+)"/g,
    )) {
      this.bazhen("shells", "close", id, "--confirm-busy");
    }
    this.bazhen("stop");
    await expect.poll(() => running(this.home), { timeout: 20_000 }).toEqual([]);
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
  const version = execFileSync(join(BUILT, "release/bazhen"), ["--version"], { encoding: "utf8" });
  expect(person.bazhen("--version").stdout).toBe(version);

  const ofTheApp = theApps(await app.evaluate(() => Object.keys(process.env)));
  expect(ofTheApp).not.toEqual([]);

  await app.close();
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
  await first.app.close();
  const stopped = person.bazhen("stop");
  expect(stopped, stopped.said).toMatchObject({ status: 0 });

  const [second, code] = await Promise.all([desktop.launch(undefined, program), person.starts()]);
  await isBazhens(second.page);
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
  await first.app.close();
  await expect.poll(isUp(person), { timeout: 60_000 }).toBe(0);
  person.bazhen("stop");

  const { page } = await desktop.launch(undefined, program);
  await says(page, "Your login shell gave no answer.");
  const said = page.getByRole("group", { name: "What it said" });
  await expect(said).toContainText("gave no environment");
  await press(page, "Open Bazhen");
  await isBazhens(page);
});
