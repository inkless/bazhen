import { mkdirSync } from "node:fs";
import { join } from "node:path";
import type { Page } from "@playwright/test";
import { workDir } from "./env.ts";
import { appPage, expect, post, test, uniqueName } from "./page.ts";

/** What the daemon's list says of the project named `name`. */
async function listed(page: Page, name: string): Promise<unknown> {
  const view: unknown = await (await page.request.get("/v1/views/work.projects")).json();
  const lists: unknown = Reflect.get(Object(Reflect.get(Object(view), "body")), "lists");
  const projects: unknown = Reflect.get(Object(lists), "projects");
  const rows: unknown[] = Array.isArray(projects) ? projects : [];
  return rows.find((row) => Reflect.get(Object(row), "name") === name);
}

/** A folder of the run's, made. */
function madeFolder(name: string): string {
  const folder = join(workDir(), name);
  mkdirSync(folder);
  return folder;
}

test("a project's folder, letters and worktrees are kept together or not at all, and it can be forgotten", async ({
  page,
}) => {
  const [lark, wren] = [uniqueName("lark"), uniqueName("wren")];
  const [folder, moved] = [madeFolder(lark), madeFolder(`${lark}-moved`)];
  await post(page, "/v1/projects", { name: wren, folder: madeFolder(wren), prefix: "QX" });
  await post(page, "/v1/projects", { name: lark, folder, prefix: "QY" });

  await page.goto(appPage("/settings"));
  const edit = page.getByRole("button", { name: `Edit ${lark}` });
  await expect(edit).toBeVisible();
  await edit.click();
  const dialog = page.getByRole("dialog", { name: `Edit ${lark}` });
  const where = dialog.getByRole("textbox", { name: "Folder" });
  const letters = dialog.getByRole("textbox", { name: "Letters for short IDs" });
  const worktrees = dialog.getByRole("switch", { name: "Git worktree for each task" });
  await expect(worktrees).toBeChecked();
  await dialog.getByText("Git worktree for each task").click();
  await expect(worktrees).not.toBeChecked();
  await where.fill(`${moved}/no-such-folder`);
  await letters.fill("qx");
  await dialog.getByRole("button", { name: "Save" }).click();
  await expect(where).toHaveAccessibleDescription(/does not exist\.$/);
  await expect(where).toBeFocused();
  await expect(letters).toHaveAccessibleDescription(`QX is already used by ${wren}.`);
  expect(await listed(page, lark)).toMatchObject({ folder, prefix: "QY", worktrees: true });

  await where.fill(moved);
  await letters.fill("qz");
  await dialog.getByRole("button", { name: "Save" }).click();
  await expect(dialog).toHaveCount(0);
  await expect(edit).toBeFocused();
  const row = page.getByRole("listitem").filter({ hasText: lark });
  await expect(row.locator("[title]")).toHaveAttribute("title", /-moved$/);
  expect(await listed(page, lark)).toMatchObject({ folder: moved, prefix: "QZ", worktrees: false });

  await edit.click();
  await dialog.getByRole("button", { name: "Forget project…" }).click();
  await page
    .getByRole("alertdialog", { name: `Forget ${lark}?` })
    .getByRole("button", { name: "Forget project" })
    .click();
  await expect(row).toHaveCount(0);
  await expect(page.getByRole("heading", { name: "Projects" })).toBeFocused();
  expect(await listed(page, lark)).toBeUndefined();
  await post(page, `/v1/projects/${wren}/forget`, {});
});
