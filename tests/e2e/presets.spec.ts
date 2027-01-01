import { workDir } from "./env.ts";
import { appPage, expect, post, test, uniqueName } from "./page.ts";

// What agents start with, as the daemon composes it: read from Settings, from the start form,
// and from an agent's Details.

const WORKER = "You do one task, the one in your brief.";

test("what a preset tells its agents is read from Settings", async ({ page }) => {
  await page.goto(appPage("/settings"));
  await page.getByRole("link", { name: "Read Worker" }).click();
  await expect(page).toHaveURL(/\/presets\/worker$/);
  const main = page.getByRole("main");
  await expect(main.getByRole("heading", { name: "You were started as: Worker" })).toBeVisible();
  await expect(main.getByText(WORKER)).toBeVisible();
  const shared = main.getByRole("group").filter({ hasText: "Bazhen's text" });
  // Not the mark beside its title, which a closed part shows.
  const folder = shared.locator(".starts-fold-body mark").first();
  await expect(folder).toBeHidden();
  await shared.getByText("Bazhen's text").click();
  await expect(folder).toBeVisible();
  await expect(folder).toHaveText("the project's folder");
  await main.getByRole("link", { name: "Settings" }).click();
  await expect(page).toHaveURL(/\/settings$/);
});

test("the start form keeps what is filled in while its preset is read", async ({ page }) => {
  await page.goto(appPage("/tasks"));
  await page.getByRole("button", { name: "Start an agent" }).click();
  const dialog = page.getByRole("dialog", { name: "Start an agent" });
  const name = uniqueName("wren");
  await dialog.getByRole("textbox", { name: "Directory" }).fill(workDir());
  await dialog.getByText("Worker", { exact: true }).click();
  await dialog.getByRole("textbox", { name: "Name" }).fill(name);
  const read = dialog.getByRole("button", { name: "Read what this preset says" });
  await read.click();
  await expect(page).toHaveURL(/\/presets\/worker$/);
  await expect(dialog).toHaveCount(0);
  const main = page.getByRole("main");
  await expect(main.getByText(WORKER)).toBeVisible();

  await main.getByRole("button", { name: "Start an agent" }).click();
  await expect(page).toHaveURL(/\/tasks$/);
  await expect(read).toBeFocused();
  await expect(dialog.getByRole("textbox", { name: "Directory" })).toHaveValue(workDir());
  await expect(dialog.getByRole("radio", { name: /^Worker/ })).toBeChecked();
  await expect(dialog.getByRole("textbox", { name: "Name" })).toHaveValue(name);
});

test("an agent's Details lead to the text it got, and that leads back", async ({ page }) => {
  // Wide enough for the agent and its Details side by side.
  await page.setViewportSize({ width: 1600, height: 900 });
  const name = uniqueName("wren");
  const asked = { harness: "claude-code", cwd: workDir(), name };
  const started = await post(page, "/v1/presets/worker/agents", asked);
  const agentId = String(Reflect.get(started, "agentId"));
  await page.goto(appPage(`/agents/${agentId}`));
  const details = page.getByRole("complementary", { name: "Details" });
  await details.getByRole("link", { name: "Worker" }).click();
  await expect(page).toHaveURL(new RegExp(`/agents/${agentId}/told$`));
  const main = page.getByRole("main");
  await expect(main.getByText(WORKER)).toBeVisible();
  await expect(main.locator("mark")).toHaveCount(0);

  await main.getByRole("tab", { name: "As it is today" }).click();
  await expect(main.getByText(WORKER)).toBeVisible();
  const shared = main.getByRole("group").filter({ hasText: "Bazhen's text" });
  await expect(shared.locator("mark").first()).toHaveText("the project's folder");

  await main.getByRole("link", { name: "Lead" }).click();
  await expect(page).toHaveURL(/\/presets\/lead$/);
  await page.reload();
  await main.getByRole("link", { name: `agent ${name}` }).click();
  await expect(page).toHaveURL(new RegExp(`/agents/${agentId}$`));
  await expect(details.getByRole("link", { name: "Worker" })).toBeVisible();
});
