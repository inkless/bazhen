import { workDir } from "./env.ts";
import { appPage, expect, screen, test, uniqueName } from "./page.ts";
import { launchProbe } from "./probe.ts";

// The new app's dialog that starts an agent, end to end: the page, the daemon and a holder.

test("an agent is started from another's terminal, through Go to, and its page opens", async ({
  page,
}) => {
  const { agentId } = await launchProbe(page);
  await page.goto(appPage(`/agents/${agentId}`));
  await expect.poll(() => screen(page), { timeout: 15_000 }).toContain("key-probe ready");
  await page.getByRole("textbox", { name: "Terminal input" }).focus();

  await page.keyboard.press("Control+Shift+KeyK");
  await expect(page.getByRole("textbox", { name: "Go to" })).toBeFocused();
  await page.keyboard.type("start an agent");
  await page.keyboard.press("Enter");
  const dialog = page.getByRole("dialog", { name: "Start an agent" });
  await expect(dialog.getByRole("textbox", { name: "Directory" })).toBeFocused();

  await page.keyboard.type(`${workDir()}/no-such-folder`);
  await page.keyboard.press("Enter");
  await expect(dialog.getByRole("alert")).toContainText("does not exist");
  await expect(dialog.getByRole("textbox", { name: "Directory" })).toHaveAccessibleDescription(
    /does not exist/,
  );

  const name = uniqueName("wren");
  await dialog.getByRole("textbox", { name: "Directory" }).fill(workDir());
  await dialog.getByRole("textbox", { name: "Name" }).fill(name);
  await page.keyboard.press("Enter");
  await expect(dialog).toHaveCount(0, { timeout: 20_000 });
  await expect(page).toHaveURL(/\/agents\/agent_[0-9a-f]+$/);
  await expect(page).not.toHaveURL(new RegExp(agentId));
  await expect(page.getByRole("main")).toBeFocused();
  await expect(
    page.getByRole("navigation", { name: "Rail" }).locator('[aria-current="page"]'),
  ).toContainText(name);
});
