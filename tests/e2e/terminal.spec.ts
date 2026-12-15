import type { Page, Request } from "@playwright/test";
import {
  expect,
  foregrounds,
  givePageAgentTranscript,
  kill,
  openSecondView,
  screen,
  status,
  terminalBackground,
  test,
} from "./page.ts";
import { workDir } from "./env.ts";

test("launches Claude Code from the page and types into its terminal", async ({ page }) => {
  await page.goto("/");
  await page.getByPlaceholder("/path/to/project").fill(workDir());
  await page.getByRole("button", { name: "Launch Claude Code" }).click();
  const terminal = page.getByRole("region", { name: "terminal" });
  await expect.poll(() => screen(page), { timeout: 20_000 }).toContain("Claude Code");
  await terminal.locator(".xterm-screen").click();
  await expect(status(page)).toHaveText("Driving");
  await page.keyboard.type("typed in the browser");
  await expect.poll(() => screen(page)).toContain("typed in the browser");
});

test("says in words why it can't launch an agent in a directory", async ({ page }) => {
  await page.goto("/");
  await page.getByPlaceholder("/path/to/project").fill("relative/dir");
  await page.getByRole("button", { name: "Launch Claude Code" }).click();
  await expect(page.getByRole("alert")).toHaveText(
    '"relative/dir" is not a full path: start it with / or ~/',
  );
});

const isRespawn = (r: Request) => r.method() === "POST" && r.url().endsWith("/respawn");
const isLaunch = (r: Request) =>
  r.method() === "POST" && new URL(r.url()).pathname === "/v1/agents";

/**
 * The greys the pinned Claude Code draws its secondary text in, in 24-bit colour: one per theme,
 * so which one is on screen says which theme it started in.
 */
const CLAUDE_GREY = { dark: "#999999", light: "#666666" } as const;

/** The agent's lifecycle state, as the daemon's state snapshot gives it. */
async function agentState(page: Page, agentId: string): Promise<unknown> {
  const state: unknown = await (await page.request.get("/v1/state")).json();
  const agents: unknown = Reflect.get(Object(state), "agents");
  const agent: unknown = Array.isArray(agents)
    ? agents.find((a: unknown) => Reflect.get(Object(a), "id") === agentId)
    : undefined;
  return Reflect.get(Object(agent), "state");
}

/** Launches Claude Code from `page` and waits for its TUI. */
async function launchClaude(page: Page) {
  await page.getByPlaceholder("/path/to/project").fill(workDir());
  await page.getByRole("button", { name: "Launch Claude Code" }).click();
  await expect.poll(() => screen(page), { timeout: 20_000 }).toContain("Claude Code");
}

/** Sets the theme this device starts terminals in, as the settings would, and reloads to read it. */
async function setTerminalTheme(page: Page, theme: "light" | "dark") {
  await page.evaluate((value) => {
    localStorage.setItem("bazhen.terminalTheme", value);
  }, theme);
  await page.reload();
}

test("draws an agent's terminal in the theme it started in, and respawns it in the one set", async ({
  page,
  browser,
}) => {
  await page.emulateMedia({ colorScheme: "dark" });
  await page.goto("/");
  const streams: string[] = [];
  page.on("websocket", (ws) => streams.push(ws.url()));
  await launchClaude(page);
  const agentId = new URL(page.url()).hash.replace("#/agent/", "");
  const name = await page
    .getByRole("article", { name: "agent" })
    .getByRole("heading", { level: 2 })
    .textContent();
  const dark = await terminalBackground(page);
  const opened = streams.length;

  // The page's theme is not the terminal's: switching it redraws nothing and offers no respawn.
  const notice = page.getByRole("status", { name: "theme" });
  // Its name and then its harness, so `web-1` doesn't also find `web-12`'s row.
  const row = notice.getByRole("listitem").filter({ hasText: new RegExp(`^${name} \\(`) });
  const theme = page.getByRole("radiogroup", { name: "Theme" });
  await theme.getByText("Light", { exact: true }).click();
  await expect(page.locator("html")).toHaveAttribute("data-theme", "light");
  expect(await terminalBackground(page)).toBe(dark);
  expect(streams).toHaveLength(opened);
  await expect(row).toBeHidden();
  const phone = await openSecondView(browser, "Claude Code", {
    hasTouch: true,
    colorScheme: "light",
  });
  expect(await terminalBackground(phone)).toBe(dark);
  await phone.close();

  // Set to start terminals light, the page offers it a respawn; it never reaches a model, so it
  // has no conversation to resume and isn't stopped for a theme.
  await setTerminalTheme(page, "light");
  await expect.poll(() => terminalBackground(page), { timeout: 10_000 }).toBe(dark);
  await expect(row.getByRole("button", { name: "No conversation to resume yet" })).toBeDisabled({
    timeout: 10_000,
  });

  // Once it has exited with a conversation, it respawns in light, behind the confirm.
  expect(await kill(page, agentId)).toBe(200);
  await expect.poll(() => agentState(page, agentId), { timeout: 10_000 }).toBe("exited");
  await givePageAgentTranscript(page, agentId);
  const respawn = row.getByRole("button", { name: "Respawn in light" });
  await expect(respawn).toBeEnabled({ timeout: 10_000 });
  await respawn.click();
  const respawned = page.waitForRequest(isRespawn);
  await page.getByRole("alertdialog").getByRole("button", { name: "Respawn in light" }).click();
  expect((await respawned).postDataJSON()).toMatchObject({ theme: "light" });
  // Its new incarnation is drawn light. (The conversation it was given is no real one, so what it
  // draws here says nothing; the launch test covers that.)
  await expect.poll(() => terminalBackground(page), { timeout: 20_000 }).not.toBe(dark);
  await expect(row).toBeHidden();
});

test("starts Claude Code in the terminal theme set on the device, not the page's", async ({
  page,
}) => {
  await page.emulateMedia({ colorScheme: "light" });
  await page.goto("/");
  const first = page.waitForRequest(isLaunch);
  await launchClaude(page);
  await expect.poll(() => foregrounds(page)).toContain(CLAUDE_GREY.dark);

  await setTerminalTheme(page, "light");
  const second = page.waitForRequest(isLaunch);
  await launchClaude(page);
  await expect.poll(() => foregrounds(page), { timeout: 20_000 }).toContain(CLAUDE_GREY.light);
  expect(await foregrounds(page)).not.toContain(CLAUDE_GREY.dark);
  expect([(await first).postDataJSON(), (await second).postDataJSON()]).toEqual([
    expect.objectContaining({ theme: "dark" }),
    expect.objectContaining({ theme: "light" }),
  ]);
});
