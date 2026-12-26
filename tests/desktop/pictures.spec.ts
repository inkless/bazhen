import { expect, test } from "./desktop.ts";

for (const scheme of ["light", "dark"] as const) {
  test(`draws the notice in ${scheme}`, async ({ desktop }, info) => {
    const { app, page } = await desktop.launch();
    await app.evaluate(({ nativeTheme }, to) => {
      nativeTheme.themeSource = to;
    }, scheme);
    await expect(page.getByRole("heading")).toHaveText("Bazhen isn't running on this computer.");
    await expect(page.locator("body")).toHaveCSS(
      "background-color",
      { light: "rgb(252, 252, 250)", dark: "rgb(17, 19, 21)" }[scheme],
    );
    await info.attach(`notice-${scheme}.png`, {
      body: await page.screenshot(),
      contentType: "image/png",
    });
  });
}
