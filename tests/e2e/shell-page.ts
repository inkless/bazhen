import { join } from "node:path";
import { fileURLToPath } from "node:url";
import type { Page } from "@playwright/test";
import { readKeyLog } from "../support/key-log.ts";
import { workDir } from "./env.ts";
import { appPage, expect, post, screen, terminalGrid, viewportTop } from "./page.ts";

// A shell's page of the web app, for the suites that drive a terminal on one.

const PROBE = fileURLToPath(new URL("../support/key-probe.ts", import.meta.url));
/** A line that ends at a shell's prompt: xterm pads the rest of the row with blanks. */
export const PROMPT = /[$#%>][\s\u00a0]*$/m;
/** Where the terminal says how large it is, and for whom. */
export const size = (page: Page) => page.locator(".terminal-size");
export const input = (page: Page) => page.getByRole("textbox", { name: "Terminal input" });

/** The shells this file opened, closed after each test so the run's other suites see their own. */
const opened: string[] = [];

/** Closes the shells `openShell` opened, for a file's `afterEach`. */
export async function closeOpenedShells(page: Page): Promise<void> {
  const state: unknown = await (await page.request.get("/v1/state")).json();
  const listed: unknown = Reflect.get(Object(state), "shells");
  const mine = opened.splice(0);
  for (const found of Array.isArray(listed) ? listed : []) {
    const id = String(Reflect.get(Object(found), "id"));
    if (!mine.includes(id)) continue;
    await post(page, `/v1/shells/${id}/close`, {
      generation: Reflect.get(Object(found), "generation"),
      confirmBusy: true,
    });
  }
}

/** Has `closeOpenedShells` close the shell of `id`, which the page opened itself. */
export const closeLater = (id: string) => void opened.push(id);

/** Opens a shell over the API, standalone in a folder or an agent's, and answers its id. */
export async function openShell(
  page: Page,
  where: { cwd: string } | { linkedAgentId: string },
): Promise<string> {
  const id = String(Reflect.get(await post(page, "/v1/shells", where), "terminalId"));
  closeLater(id);
  return id;
}

/**
 * Opens the page of a new shell in the work directory, focuses its terminal, and answers its id.
 * `waitUntil` is when the page counts as open: a font it fetches as it starts holds back `load`.
 */
export async function shell(
  page: Page,
  waitUntil: "load" | "domcontentloaded" = "load",
): Promise<string> {
  const id = await openShell(page, { cwd: workDir() });
  await page.goto(appPage(`/shells/${id}`), { waitUntil });
  await expect.poll(() => screen(page, id), { timeout: 15_000 }).toMatch(PROMPT);
  await input(page).focus();
  return id;
}

/** Types `line` at the shell's prompt, and Enter. */
export async function run(page: Page, line: string): Promise<void> {
  await page.keyboard.type(line);
  await page.keyboard.press("Enter");
}

/** Runs the key probe in a new shell, driven by this page. */
export async function probe(page: Page, ...options: string[]) {
  const id = await shell(page);
  const log = join(workDir(), `shell-keys-${Date.now().toString(36)}.log`);
  await run(page, [process.execPath, PROBE, log, ...options].map((arg) => `'${arg}'`).join(" "));
  await expect.poll(() => screen(page, id), { timeout: 15_000 }).toContain("key-probe ready");
  await expect(size(page)).toHaveAttribute("data-driving", "true");
  const all = () =>
    readKeyLog(log)
      .map((chunk) => chunk.hex)
      .join("");
  // The terminal reports its focus as the probe asks for it, which can arrive after "ready" is drawn.
  await expect.poll(all).toContain(Buffer.from("\x1b[I").toString("hex"));
  return {
    id,
    /** How much the program has received so far: a point to read on from. */
    mark: () => all().length,
    /** What the program received after `mark`, as hex. */
    received: (mark: number) => all().slice(mark),
  };
}

/** Moves the mouse to the start of a cell of the terminal, `row` counted in its buffer. */
export async function toCell(page: Page, id: string, col: number, row: number) {
  const box = await page.locator(".terminal-well").locator(".xterm-screen").boundingBox();
  const [cols = 0, rowCount = 0] = String(await terminalGrid(page, id))
    .split("x")
    .map(Number);
  const y = row - (await viewportTop(page, id));
  await page.mouse.move(
    (box?.x ?? 0) + (col * (box?.width ?? 0)) / cols + 1,
    (box?.y ?? 0) + ((y + 0.5) * (box?.height ?? 0)) / rowCount,
    { steps: 5 },
  );
}
