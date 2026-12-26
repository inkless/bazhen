import { expect, standIn, test } from "./desktop.ts";

for (const scheme of ["light", "dark"] as const) {
  test(`draws the notice in ${scheme}`, async ({ desktop }, info) => {
    const gone = await standIn();
    await gone.close();
    const { app, page } = await desktop.launch(gone.origin);
    await app.evaluate(({ nativeTheme }, to) => {
      nativeTheme.themeSource = to;
    }, scheme);
    await expect(page.getByRole("button", { name: "Try again" })).toBeFocused();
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
