import { mkdirSync } from "node:fs";
import { basename, join } from "node:path";
import { workDir } from "./env.ts";
import { appPage, expect, test, uniqueName } from "./page.ts";
import { launchProbe, launchProbeIn } from "./probe.ts";

// Wide enough for the rail, the agent and its Details side by side.
test.use({ viewport: { width: 1600, height: 900 } });

test("an agent is listed in the rail, opened and renamed from there, and moves to the ended once closed", async ({
  page,
}) => {
  const { agentId } = await launchProbe(page);
  await page.goto(appPage("/needs-you"));
  const rail = page.getByRole("navigation", { name: "Rail" });
  const line = rail.locator(`[data-agent="${agentId}"]`);
  const button = line.getByRole("button");
  await expect(line.locator(".agent-line-word")).toHaveText(/\w/);

  await button.click();
  await expect(page).toHaveURL(new RegExp(`/agents/${agentId}$`));
  await expect(button).toHaveAttribute("aria-current", "page");

  const name = uniqueName("wren");
  await button.focus();
  await page.keyboard.press("F2");
  await expect(rail.getByRole("textbox", { name: "Name" })).toBeFocused();
  await page.keyboard.press("Control+A");
  await page.keyboard.type(name);
  await page.keyboard.press("Enter");
  await expect(line).toContainText(name);
  await expect(button).toBeFocused();

  const details = page.getByRole("complementary", { name: "Details" });
  await details.getByRole("button", { name: "Close…" }).click();
  await page.getByRole("alertdialog").getByRole("button", { name: "Close agent" }).click();
  await expect(line).toHaveCount(0, { timeout: 20_000 });
  await rail.getByRole("button", { name: "Show ended" }).click();
  await expect(line).toContainText(name);
  await expect(line.locator(".agent-line-word")).toHaveText("closed", { ignoreCase: true });
});

/** A folder of its own for a project, its name `name` and then what no other test's has. */
function projectDir(name: string): string {
  const dir = join(workDir(), uniqueName(name));
  mkdirSync(dir);
  return dir;
}

test("the rail keeps to one project, switched from the top bar and kept over a reload", async ({
  page,
}) => {
  const dir = projectDir("fernhill");
  const [here, there] = [basename(workDir()), basename(dir)];
  const { agentId: first } = await launchProbe(page);
  const { agentId: second } = await launchProbeIn(page, dir);
  await page.goto(appPage(`/agents/${first}`));
  const rail = page.getByRole("navigation", { name: "Rail" });
  const line = (id: string) => rail.locator(`[data-agent="${id}"]`);
  const switcher = page.getByRole("banner").getByRole("button", { name: /^Project: / });
  await expect(switcher).toHaveAccessibleName(new RegExp(`^Project: ${here} `));
  await expect(line(first)).toBeVisible();
  await expect(line(second)).toHaveCount(0);

  await switcher.click();
  await expect(page.getByRole("searchbox", { name: "Filter projects" })).toBeFocused();
  await page.keyboard.type(there);
  await page.keyboard.press("Enter");
  await expect(page).toHaveURL(new RegExp(`/agents/${second}$`));
  await expect(switcher).toBeFocused();
  await expect(line(second)).toBeVisible();
  await expect(line(first)).toHaveCount(0);

  await page.keyboard.press("Control+Shift+Semicolon");
  await expect(page).toHaveURL(new RegExp(`/agents/${first}$`));
  await expect(line(first)).toBeVisible();
  await page.keyboard.press("Control+Shift+Semicolon");
  await expect(page).toHaveURL(new RegExp(`/agents/${second}$`));

  await page.goto(appPage("/needs-you"));
  await expect(switcher).toHaveAccessibleName(new RegExp(`^Project: ${there} 1 agent$`));
  await expect(line(second)).toBeVisible();
  await page.keyboard.press("Control+Shift+ArrowDown");
  await expect(page).toHaveURL(new RegExp(`/agents/${second}$`));
});

for (const { width, hints } of [
  { width: 600, hints: 0 },
  { width: 840, hints: 3 },
]) {
  test(`a long project name is cut to fit a top bar ${width}px wide, with ${hints} key hints`, async ({
    page,
  }) => {
    await launchProbeIn(page, projectDir("a-project-with-a-name-far-too-long-for-the-bar"));
    await page.setViewportSize({ width, height: 900 });
    await page.goto(appPage("/tasks"));
    const bar = page.getByRole("banner");
    const switcher = bar.getByRole("button", { name: /^Project: / });
    await expect(switcher).toBeInViewport({ ratio: 1 });
    await expect(bar.getByRole("button", { name: "Keys" })).toBeInViewport({ ratio: 1 });
    await expect(bar.locator("kbd").filter({ visible: true })).toHaveCount(hints);
    const [name, cut, tasks] = await Promise.all([
      switcher.locator(".project-switcher-name").boundingBox(),
      switcher.boundingBox(),
      bar.getByRole("link", { name: "Tasks", exact: true }).boundingBox(),
    ]);
    // Room for some 11 letters, enough to tell one project from another.
    expect(name?.width ?? 0).toBeGreaterThan(80);
    expect((cut?.x ?? 0) + (cut?.width ?? 0)).toBeLessThanOrEqual(tasks?.x ?? 0);
  });
}

test("Mod+↓ opens the rail's first agent from a page of no agent, with the rail hidden", async ({
  page,
}) => {
  await launchProbe(page);
  await page.goto(appPage("/needs-you"));
  const rail = page.getByRole("navigation", { name: "Rail" });
  const first = rail.locator("[data-agent]").first();
  await expect(first).toBeVisible();
  const id = await first.getAttribute("data-agent");
  await page.keyboard.press("Control+Shift+KeyB");
  await expect(rail).toHaveCount(0);
  await page.keyboard.press("Control+Shift+ArrowDown");
  await expect(page).toHaveURL(new RegExp(`/agents/${id}$`));
});
