import { mkdir } from "node:fs/promises";
import { basename, join } from "node:path";
import type { Page } from "@playwright/test";
import { postHook } from "../support/hooks.ts";
import { sessionOf, socketCall } from "./daemons.ts";
import { workDir } from "./env.ts";
import {
  appPage,
  daemonHome,
  expect,
  makeProject,
  newContext,
  startAgent,
  test,
  uniqueName,
} from "./page.ts";

// What agents spent, from the status line that says it to the page that shows it.

/** Has the agent's Claude Code say its session has cost `dollars` in all, as its status line does. */
async function reportCost(agentId: string, dollars: number): Promise<void> {
  const home = daemonHome();
  await postHook(home, agentId, "statusline", {
    hook_event_name: "Status",
    session_id: await sessionOf(home, agentId),
    model: { id: "claude-opus-4-8", display_name: "Opus" },
    cost: { total_cost_usd: dollars },
  });
}

/** The dollars the daemon has counted in 7 days to the project named `project`, in millionths. */
async function counted(project: string): Promise<unknown> {
  const path = `/v1/spending?days=7&limit=1&project=${encodeURIComponent(project)}`;
  const answer: unknown = await socketCall(daemonHome(), "GET", path);
  return Reflect.get(Object(Reflect.get(Object(answer), "total")), "usdMicros");
}

/** An agent that has spent 12 dollars in a new project of its own, which other specs' don't reach. */
async function spender(page: Page) {
  const folder = join(workDir(), uniqueName("larch"));
  await mkdir(folder);
  await makeProject(page, folder);
  const [project, name] = [basename(folder), uniqueName("wren")];
  const agentId = await startAgent(page, name, folder);
  // What a session has cost before its first report isn't this agent's.
  await reportCost(agentId, 0);
  await reportCost(agentId, 12);
  await expect.poll(() => counted(project)).toBe(12_000_000);
  return { project, name, agentId };
}

test("what an agent spent is read from Settings, by project and agent", async ({ page }) => {
  const { project, name, agentId } = await spender(page);
  await page.goto(appPage("/settings"));
  const part = page.getByRole("region", { name: "Spending" });
  await expect(part.getByText(/^About \$\d+ in 7 days$/)).toBeVisible();
  await part.getByRole("link", { name: "Open Spending" }).click();
  await expect(page).toHaveURL(/\/spending$/);

  const main = page.getByRole("main");
  await main.getByRole("button", { name: project }).click();
  await expect(main.getByRole("heading", { name: "About $12 in 7 days" })).toBeVisible();
  await main.getByText("30 days", { exact: true }).click();
  await expect(main.getByRole("heading", { name: "About $12 in 30 days" })).toBeVisible();
  const days = main.getByRole("slider");
  await expect(days).toHaveAttribute("aria-valuetext", "Today: $12");
  await days.press("ArrowLeft");
  await expect(days).toHaveAttribute("aria-valuetext", /: \$0$/);

  await main.getByRole("link", { name }).click();
  await expect(page).toHaveURL(new RegExp(`/agents/${agentId}$`));
  await page.goBack();
  await expect(main.getByRole("heading", { name: "About $12 in 30 days" })).toBeVisible();
  await main.getByRole("link", { name: "Settings" }).click();
  await expect(page).toHaveURL(/\/settings$/);
});

test("a tap on a bar of the 30 days says what was spent on it", async ({ browser, page }) => {
  await spender(page);
  const context = await newContext(browser, {
    hasTouch: true,
    viewport: { width: 390, height: 844 },
  });
  try {
    const phone = await context.newPage();
    await phone.goto(appPage("/spending"));
    await phone.getByRole("main").getByText("30 days", { exact: true }).click();
    const days = phone.getByRole("slider");
    await expect(days).toHaveAttribute("aria-valuetext", /^Today: /);
    const box = await days.boundingBox();
    if (box === null) throw new Error("the days aren't drawn");
    const tap = (day: number) =>
      phone.touchscreen.tap(box.x + (box.width * (day + 0.5)) / 30, box.y + box.height / 2);
    await tap(0);
    await expect(days).toHaveValue("0");
    await tap(12);
    await expect(days).toHaveValue("12");
  } finally {
    await context.close();
  }
});
