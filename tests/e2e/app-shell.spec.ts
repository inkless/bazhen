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
