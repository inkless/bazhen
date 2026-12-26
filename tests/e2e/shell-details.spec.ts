import { expect, screen, test } from "./page.ts";
import { closeOpenedShells, input, run, shell } from "./shell-page.ts";

// Wide enough for the rail, the shell and its Details side by side.
test.use({ viewport: { width: 1600, height: 900 } });

test.afterEach(({ page }) => closeOpenedShells(page));

test("a shell opened from the rail is listed there, renamed in Details, and gone once closed", async ({
  page,
}) => {
  const before = await shell(page);
  const rail = page.getByRole("navigation", { name: "Rail" });
  const details = page.getByRole("complementary", { name: "Details" });
  await rail.getByRole("button", { name: "New shell" }).click();
  await expect(page).not.toHaveURL(new RegExp(`/shells/${before}$`));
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
  await expect(line).toHaveCount(0);
  await expect(page).toHaveURL(new RegExp(`/shells/${before}$`));
  await expect(input(page)).toBeFocused();
});

test("a shell asks before closing over a program, by its name, and closes once told to", async ({
  page,
}) => {
  const id = await shell(page);
  await run(page, "sleep 300");
  const details = page.getByRole("complementary", { name: "Details" });
  await details.getByRole("button", { name: "Close…" }).click({ timeout: 15_000 });
  const confirm = page.getByRole("alertdialog");
  await expect(confirm).toContainText("sleep is running in it, and ends with it.");
  await confirm.getByRole("button", { name: "Close shell" }).click();
  const state = async () => (await page.request.get("/v1/state")).text();
  await expect.poll(state, { timeout: 15_000 }).not.toContain(id);
});
