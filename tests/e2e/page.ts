import { readFile, writeFile } from "node:fs/promises";
import { basename, join } from "node:path";
import type {
  APIResponse,
  Browser,
  BrowserContext,
  BrowserContextOptions,
  Page,
} from "@playwright/test";
import { expect, test as routedTest } from "./page-base.ts";
import { giveTranscript } from "../support/transcript.ts";
import { workDir } from "./env.ts";
import {
  appOrigin,
  closableAgents,
  closeAgents,
  e2eDaemons,
  homeOf,
  isRuntime,
  sessionOf,
  socketCall,
  type Runtime,
} from "./daemons.ts";
import { giveKey, keyAt, passOf } from "./pairing.ts";

/** The options each project gives its tests: `home`, its daemon's. */
export interface DaemonOptions {
  readonly home: string;
}

/**
 * Playwright's test, closing the agents each test opened once it ends, and when its worker stops,
 * every agent still open on its daemon: those a `beforeAll` opened, and all of its project's
 * before the next project starts.
 * Its browser is a paired one, unless the test turns `paired` off.
 * Its page's routes stop before the test's context closes (page-base.ts).
 */
export const test = routedTest.extend<
  { closesItsAgents: void; paired: boolean },
  DaemonOptions & { closesAgentsLeft: void }
>({
  home: ["", { scope: "worker", option: true }],
  paired: [true, { option: true }],
  context: async ({ context, home, paired }, use) => {
    if (paired) await giveKey(context, await keyAt(home));
    await use(context);
  },
  closesAgentsLeft: [
    async ({ home }, use) => {
      await use();
      await closeAgents(home, await closableAgents(home));
    },
    { scope: "worker", auto: true, timeout: 120_000 },
  ],
  closesItsAgents: [
    async ({ home }, use) => {
      const before = new Set((await closableAgents(home)).map(({ id }) => id));
      await use();
      await closeAgents(
        home,
        (await closableAgents(home)).filter(({ id }) => !before.has(id)),
      );
    },
    { auto: true, timeout: 30_000 },
  ],
});

export { expect };

/** The runtime the running test's daemon makes its terminals on: its project's name. */
export function runtime(): Runtime {
  const name = test.info().project.name;
  if (!isRuntime(name)) throw new Error(`project ${name} names no runtime`);
  return name;
}

/** The home of the running test's daemon. */
export const daemonHome = () => homeOf(runtime());

type Hook =
  | "screen"
  | "top"
  | "alternate"
  | "gliding"
  | "foregrounds"
  | "font"
  | "fontFamily"
  | "cursor"
  | "grid";

/**
 * Reads one of a terminal view's test hooks: `terminalId`'s, or with none the page's first, as
 * when it shows a single terminal.
 */
const read = (page: Page, hook: Hook, terminalId?: string) =>
  page.evaluate(
    ([name, id]) => {
      const views: unknown = Reflect.get(globalThis, "bazhenViews");
      const view: unknown =
        id === undefined ? Object.values(Object(views))[0] : Reflect.get(Object(views), id);
      const fn: unknown = Reflect.get(Object(view), name);
      return typeof fn === "function" ? (fn() as unknown) : undefined;
    },
    [hook, terminalId] as const,
  );

/** The web app's page on the dev server beside the running test's daemon, at `path`. */
export function appPage(path = ""): string {
  const daemon = e2eDaemons().find((d) => d.runtime === runtime());
  if (daemon === undefined) throw new Error(`no daemon runs ${runtime()}`);
  return `${appOrigin(daemon)}${path}`;
}

/** A terminal's screen as text, read from xterm's buffer whichever renderer draws it. */
export async function screen(page: Page, terminalId?: string): Promise<string> {
  const text = await read(page, "screen", terminalId);
  return typeof text === "string" ? text : "";
}

/** A name no other agent of this run holds, so a retried test doesn't find its last one's. */
export const uniqueName = (base: string) => `${base}-${Date.now().toString(36)}`;

/** Another browser of the run's, paired as the test's own is. */
export async function newContext(
  browser: Browser,
  options?: BrowserContextOptions,
): Promise<BrowserContext> {
  const context = await browser.newContext(options);
  await giveKey(context, await keyAt(daemonHome()));
  return context;
}

/** Posts to the daemon's API as a paired browser does, and answers its body. */
export async function post(page: Page, path: string, body: object): Promise<object> {
  const res = await page.request.post(appPage(path), {
    headers: await passOf(await keyAt(daemonHome())),
    data: { idempotencyKey: crypto.randomUUID(), ...body },
  });
  expect(res.ok(), await res.text()).toBe(true);
  return Object(await res.json());
}

/** Reads the daemon's API as a paired browser does. */
export const get = async (page: Page, path: string): Promise<APIResponse> =>
  page.request.get(appPage(path), { headers: await passOf(await keyAt(daemonHome())) });

/** No project's id, which every daemon's order has. */
export const NO_PROJECT = "proj_01900000000070008000000000000000";

/** The ids of the projects and No project, in their order. */
export async function projectIds(page: Page): Promise<string[]> {
  const view: unknown = await (await get(page, "/v1/views/work.projects")).json();
  const lists: unknown = Reflect.get(Object(Reflect.get(Object(view), "body")), "lists");
  const projects: unknown = Reflect.get(Object(lists), "projects");
  const rows: unknown[] = Array.isArray(projects) ? projects : [];
  return rows.map((project) => String(Reflect.get(Object(project), "id")));
}

/** Makes the folder `dir` a project named as it is, and answers the project's id. */
export async function makeProject(page: Page, dir: string): Promise<string> {
  const made = await post(page, "/v1/projects", { name: basename(dir), folder: dir });
  return String(Reflect.get(made, "projectId"));
}

/** Starts Claude Code in `cwd` over the API, under `name` if given, and answers the agent's id. */
export async function startAgent(page: Page, name?: string, cwd = workDir()): Promise<string> {
  const body = { harness: "claude-code", cwd, ...(name === undefined ? {} : { name }) };
  return String(Reflect.get(await post(page, "/v1/agents", body), "agentId"));
}

/** Starts Claude Code, opens its page, and waits for its TUI; answers the agent's id. */
export async function launch(page: Page, name?: string): Promise<string> {
  const agentId = await startAgent(page, name);
  await page.goto(appPage(`/agents/${agentId}`));
  await expect.poll(() => screen(page), { timeout: 20_000 }).toContain("Claude Code");
  return agentId;
}

/** The buffer line at the top of the terminal's view: lower once it has scrolled back. */
export async function viewportTop(page: Page, terminalId?: string): Promise<number> {
  const top = await read(page, "top", terminalId);
  return typeof top === "number" ? top : -1;
}

/** Resolves once the page has drawn two frames, so a resize observer has seen what changed. */
export const twoFrames = (page: Page) =>
  page.evaluate("new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done)))");

/** Whether the view shows the terminal's live screen, not the page's scrollback above it. */
export async function atBottom(page: Page, terminalId?: string): Promise<boolean> {
  const rows = Number((await terminalGrid(page, terminalId))?.split("x")[1]);
  const lines = (await screen(page, terminalId)).split("\n").length;
  return (await viewportTop(page, terminalId)) + rows === lines;
}

/** Whether a released swipe is still carrying the terminal on. */
export const gliding = async (page: Page, terminalId?: string) =>
  (await read(page, "gliding", terminalId)) === true;

/** Whether the daemon has told the page the program is on its alternate screen. */
export const onAlternateScreen = async (page: Page, terminalId?: string) =>
  (await read(page, "alternate", terminalId)) === true;

/** The font family the terminal draws in, as xterm.js was given it. */
export async function terminalFontFamily(page: Page): Promise<string | null> {
  const family = await read(page, "fontFamily");
  return typeof family === "string" ? family : null;
}

/** The size in px the terminal's text is drawn in. */
export const terminalFontSize = (page: Page) => read(page, "font");

/** The terminal's columns and rows, `120x40`, which follow the cell its font measures. */
export async function terminalGrid(page: Page, terminalId?: string): Promise<string | null> {
  const grid = await read(page, "grid", terminalId);
  return typeof grid === "string" ? grid : null;
}

export const terminalCursor = (page: Page, terminalId: string) => read(page, "cursor", terminalId);

/**
 * An expression for each of the page's bundled terminal faces, with whether it has loaded, failed
 * or not started.
 */
export const BUNDLED_FACES = `[...document.fonts]
    .map((face) => [face, face.family.replaceAll('"', "")])
    .filter(([, family]) => family.startsWith("JetBrainsMono NFM"))
    .map(([face, family]) => family + " " + face.weight + " " + face.style + ": " + face.status)`;
/** {@link BUNDLED_FACES}, read now. */
export const bundledFaces = (page: Page): Promise<string[]> =>
  page.evaluate<string[]>(BUNDLED_FACES);

/** Each colour the terminal's text is written in: `#rrggbb`, a palette index, or `default`. */
export async function foregrounds(page: Page): Promise<string[]> {
  const colours = await read(page, "foregrounds");
  return Array.isArray(colours) ? colours.filter((c) => typeof c === "string") : [];
}

/** The agent of `agentId`, as the daemon's state says. */
async function agentOf(page: Page, agentId: string): Promise<unknown> {
  const state: unknown = await (await get(page, "/v1/state")).json();
  const agents: unknown = Reflect.get(Object(state), "agents");
  return Array.isArray(agents)
    ? agents.find((agent: unknown) => Reflect.get(Object(agent), "id") === agentId)
    : undefined;
}

/** Ends the agent's process from outside, as a crash would, through the daemon's signal command. */
export async function kill(page: Page, agentId: string): Promise<void> {
  await post(page, `/v1/agents/${agentId}/signal`, {
    generation: await generationOf(page, agentId),
    signal: "SIGKILL",
  });
}

/** The agent's terminal's generation, as the daemon's state says. */
export const generationOf = async (page: Page, agentId: string): Promise<unknown> =>
  Reflect.get(Object(await agentOf(page, agentId)), "generation");

/**
 * Runs `run` with `toml` at the end of the daemon's config.toml, applied, and then has the daemon as
 * it was: every spec shares it.
 */
export async function withConfig(toml: string, run: () => Promise<void>): Promise<void> {
  const home = daemonHome();
  const file = join(home, "config", "config.toml");
  const before = await readFile(file, "utf8");
  const apply = async (text: string) => {
    await writeFile(file, text);
    return socketCall(home, "POST", "/v1/config/apply");
  };
  try {
    expect(await apply(`${before}\n${toml}`)).toMatchObject({ mistakes: [] });
    await run();
  } finally {
    await apply(before);
  }
}

/** Keys for `withConfig` that step from one shell to the next, which have no default. */
export const SHELL_STEPS =
  '[keys.app]\nshell.previous = "mod+alt+arrowleft"\nshell.next = "mod+alt+arrowright"\n';

/** Chooses the theme of the page, the shells and what starts, as Settings does. */
export const chooseTheme = (theme: "system" | "light" | "dark") =>
  socketCall(daemonHome(), "POST", "/v1/theme", { idempotencyKey: crypto.randomUUID(), theme });

/** Whose colours every page and terminal of the test's daemon is drawn in. */
export const chooseColours = (colours: "bazhen" | "gruvbox") =>
  socketCall(daemonHome(), "POST", "/v1/theme/colours", {
    idempotencyKey: crypto.randomUUID(),
    colours,
  });

/**
 * Gives an agent's Claude Code session a conversation to resume, as its hooks would report it.
 * Its own TUI names a transcript it hasn't written, so only once that TUI has exited.
 */
export async function giveAgentTranscript(agentId: string): Promise<void> {
  const home = daemonHome();
  await giveTranscript(home, agentId, await sessionOf(home, agentId));
}
