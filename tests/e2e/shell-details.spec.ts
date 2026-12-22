import { appPage, expect, screen, test } from "./page.ts";

// Wide enough for the rail, the shell and its Details side by side.
test.use({ viewport: { width: 1600, height: 900 } });

test("a shell opened from the rail is listed there, renamed in Details, and gone once closed", async ({
  page,
}) => {
  await page.goto(appPage());
  const rail = page.getByRole("navigation", { name: "Rail" });
  const details = page.getByRole("complementary", { name: "Details" });
  await rail.getByRole("button", { name: "New shell" }).click();
  await expect(page).toHaveURL(/\/shells\/term_/);
  const path = new URL(page.url()).pathname;
  const line = rail.locator(`a[href="${path}"]`);
  await expect(line).toBeVisible();

  const name = `shell-${Date.now().toString(36)}`;
  await details.getByRole("button", { name: "Rename" }).click();
  await details.getByRole("textbox", { name: "Name" }).fill(name);
  await details.getByRole("button", { name: "Save" }).click();
  await expect(line).toContainText(name);

  // Until its prompt draws, its profile may still run in the foreground, which a close asks about.
  await expect.poll(() => screen(page), { timeout: 15_000 }).toMatch(/[$#%>] *$/m);
  await details.getByRole("button", { name: "Close", exact: true }).click();
  await expect(page.getByRole("main")).toContainText("This shell is closed.");
  await expect(line).toHaveCount(0);
});
