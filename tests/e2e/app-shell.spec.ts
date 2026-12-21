import { appOrigin, e2eDaemons } from "./daemons.ts";
import { expect, runtime, test } from "./page.ts";

/** The new web app's page, on the dev server beside this project's daemon. */
function appPage(): string {
  const daemon = e2eDaemons().find((d) => d.runtime === runtime());
  if (daemon === undefined) throw new Error(`no daemon runs ${runtime()}`);
  return appOrigin(daemon);
}

test("the new app's page draws the shell's frame: the rail, the centre and Details", async ({
  page,
}) => {
  await page.goto(appPage());
  await expect(page.getByRole("main")).toBeVisible();
  await expect(page.getByRole("navigation", { name: "Rail" })).toHaveCount(1);
  await expect(page.getByRole("complementary", { name: "Details" })).toHaveCount(1);
});

test("the new app opens on Needs you, and its rail's link goes back there", async ({ page }) => {
  await page.goto(appPage());
  await expect(page).toHaveURL(/\/needs-you$/);
  await page.goto(`${appPage()}/settings`);
  await expect(page.getByRole("main")).toContainText("Settings aren't here yet.");
  await page
    .getByRole("navigation", { name: "Rail" })
    .getByRole("link", { name: /Needs you/ })
    .click();
  await expect(page).toHaveURL(/\/needs-you$/);
});

test("the new app says when no screen is at an address", async ({ page }) => {
  await page.goto(`${appPage()}/nowhere`);
  await expect(page.getByRole("main")).toContainText("Nothing is at this address.");
});
