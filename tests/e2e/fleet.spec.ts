import { appPage, expect, test, uniqueName } from "./page.ts";
import { launchProbe } from "./probe.ts";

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

test("Mod+↓ opens the fleet's first agent from a page of no agent, with the rail hidden", async ({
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
