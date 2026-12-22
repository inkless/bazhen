import type { Page } from "@playwright/test";
import { workDir } from "./env.ts";
import { appPage, expect, screen } from "./page.ts";

// A shell's page of the web app, for the suites that drive a terminal on one.

/** A line that ends at a shell's prompt: xterm pads the rest of the row with blanks. */
export const PROMPT = /[$#%>][\s\u00a0]*$/m;
export const input = (page: Page) => page.getByRole("textbox", { name: "Terminal input" });

/**
 * Posts to the daemon's API, and answers its body. It sends the page's Origin, as a browser does: a
 * paired browser's action without one is refused.
 */
export async function post(page: Page, path: string, body: object): Promise<object> {
  const res = await page.request.post(appPage(path), {
    headers: { origin: new URL(appPage()).origin },
    data: { idempotencyKey: crypto.randomUUID(), ...body },
  });
  expect(res.ok(), await res.text()).toBe(true);
  return Object(await res.json());
}

/** The shells this file opened, closed after each test so the run's other suites see their own. */
const opened: string[] = [];

/** Closes the shells `shell` opened, for a file's `afterEach`. */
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

/**
 * Opens the page of a new shell in the work directory, focuses its terminal, and answers its id.
 * `waitUntil` is when the page counts as open: a font it fetches as it starts holds back `load`.
 */
export async function shell(
  page: Page,
  waitUntil: "load" | "domcontentloaded" = "load",
): Promise<string> {
  const id = String(Reflect.get(await post(page, "/v1/shells", { cwd: workDir() }), "terminalId"));
  opened.push(id);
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
