import { once } from "node:events";
import { mkdirSync, rmSync, utimesSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { dirname, join } from "node:path";
import type { Locator, Page } from "@playwright/test";
import { workDir } from "./env.ts";
import { openNeeds, raiseQuestion } from "./needs.ts";
import { appPage, daemonHome, expect, get, launch, test, uniqueName } from "./page.ts";
import { launchProbe } from "./probe.ts";
import { softKeyboard } from "./soft-keyboard.ts";
import { actOf, startOn } from "./tasks.ts";

type Files = Readonly<Record<string, string | Uint8Array>>;

/**
 * Writes `files` in `folder`, by their paths, each written to after the one before, and all just
 * now.
 */
function write(folder: string, files: Files) {
  const all = Object.entries(files);
  const first = Date.now() / 1000 - all.length;
  for (const [i, [path, text]] of all.entries()) {
    mkdirSync(dirname(join(folder, path)), { recursive: true });
    writeFileSync(join(folder, path), text);
    utimesSync(join(folder, path), first + i, first + i);
  }
}

/**
 * Makes an open task whose folder holds `files`, and answers its ids, title and folder, and the
 * agent on it.
 */
async function taskWith(page: Page, files: Files) {
  const name = uniqueName("files");
  const title = `Read what ${name} wrote`;
  await page.goto(appPage("/tasks"));
  const act = actOf(page);
  const { taskId, shortId } = await act("/v1/tasks", { title, brief: "Write it down." });
  const agentId = await startOn(page, taskId, name);
  const shown: unknown = await (await get(page, `/v1/tasks/${taskId}`)).json();
  const folder = String(Reflect.get(Object(shown), "folder"));
  write(folder, files);
  // Every spec shares the daemon, and one of them expects no open task.
  const finish = () => act(`/v1/tasks/${taskId}/finish`, { outcome: "done" });
  return { taskId: String(taskId), agentId, shortId: String(shortId), title, folder, finish };
}

/** Writes a file in two projects of the notebook `folder` is a task's in, to have a choice of project. */
function writeInTwoProjects(folder: string) {
  const notebook = folder.replace(/(\/projects\/[^/]+)?\/tasks\/[^/]+$/, "");
  for (const project of [uniqueName("one"), uniqueName("two")]) {
    write(join(notebook, "projects", project), { "plan.md": "# The plan\n" });
  }
}

/** What was written in the task called `title`, on the notebook's page. */
const writtenIn = (notebook: Locator, title: string) =>
  notebook
    .getByRole("listitem")
    .filter({ has: notebook.page().getByRole("link", { name: title, exact: true }) });

/** Picks every project on the notebook's page. */
async function showAllProjects(page: Page) {
  await page
    .getByRole("region", { name: "Notebook" })
    .getByRole("button", { name: /^Project: / })
    .click();
  const choices = page.getByRole("listbox");
  await choices.getByRole("option", { name: "All projects" }).click();
  await expect(choices).toHaveCount(0);
}

/** The address of the file at `path` of the task's folder, wherever in the notebook that is. */
const pageOf = (shortId: string, path: string) =>
  new RegExp(`/notebook/(.+/)?${shortId}/${path.replaceAll(".", "\\.")}$`);

/** The address of an agent with the file at `path` of the folder called `folder` open in its Details. */
const besideAgent = (agentId: string, folder: string, path: string) =>
  new RegExp(`/agents/${agentId}/files/(.+/)?${folder}/${path.replaceAll(".", "\\.")}$`);

/** The address of an agent with no file open. */
const agentPage = (id: string) => new RegExp(`/agents/${id}$`);

const LONG = Array.from({ length: 80 }, (_, i) => `Line ${i}.`).join("\n\n");

test("opens a task's file from its page, goes about in it, and back", async ({ page }) => {
  const odd = "files/a b#c%2e?.txt";
  const { taskId, shortId, title, finish } = await taskWith(page, {
    "plan.md": `# The plan\n\nSee [the notes](notes.md).\n\n${LONG}\n\n## The end\n`,
    "notes.md": "# The notes\n",
    [odd]: "<b>as it is</b>",
    "files/a.bin": "a\0b",
  });
  await page.goto(appPage(`/tasks/${taskId}`));
  const listed = page.getByRole("article", { name: title }).getByRole("region", { name: "Files" });
  const names = listed.getByRole("link").locator(".page-tree-name");
  await expect(names).toHaveText(["notes.md", "plan.md"]);
  await listed.getByRole("row", { name: "files" }).click();
  await expect(names).toHaveText(["a b#c%2e?.txt", "a.bin", "notes.md", "plan.md"]);
  await listed.getByRole("link", { name: "plan.md" }).click();

  const plan = page.getByRole("article", { name: "plan.md" });
  const files = page.getByRole("navigation", { name: "Files beside it" });
  await expect(plan.getByRole("heading", { name: "The plan" })).toBeVisible();
  await expect(files.getByRole("link", { name: title })).toBeVisible();
  await expect(files.locator("[aria-current=page]")).toHaveText("plan.md");
  const end = plan.getByRole("heading", { name: "The end" });
  await expect(end).not.toBeInViewport();
  await page
    .getByRole("navigation", { name: "On this page" })
    .getByRole("button", { name: "The end" })
    .click();
  await expect(end).toBeInViewport();
  await expect(end).toBeFocused();

  await expect(page).toHaveURL(pageOf(shortId, "plan.md"));
  await plan.getByRole("link", { name: "the notes" }).click();
  await expect(page.getByRole("heading", { name: "The notes" })).toBeVisible();
  await files.getByRole("row", { name: "files" }).click();
  await files.getByRole("link", { name: "a b#c%2e?.txt" }).click();
  await expect(page.getByText("<b>as it is</b>", { exact: true })).toBeVisible();
  // The address names the file alone, so it opens the same one on its own.
  await page.reload();
  await expect(page.getByText("<b>as it is</b>", { exact: true })).toBeVisible();
  // Its folder is open there too, as it is the page's.
  await files.getByRole("link", { name: "a.bin" }).click();
  await expect(page.getByText("It is neither text nor a kind of picture")).toBeVisible();
  await page.getByRole("link", { name: `Back to ${shortId}` }).click();
  await expect(page).toHaveURL(new RegExp(`/tasks/${shortId}$`));
  await expect(page.getByRole("banner").getByRole("link", { name: "Tasks" })).toHaveAttribute(
    "aria-current",
    "true",
  );
  await finish();
});

test("opens in place the page a question under Needs you names, by its daemon's own address, and goes back to it", async ({
  page,
}) => {
  const { shortId, folder, finish } = await taskWith(page, { "design.md": "# The design\n" });
  // One with no work asks: the turn an agent starts its task with would close the question.
  const agentId = await launch(page, uniqueName("asks"));
  const health: unknown = await (await get(page, "/v1/health")).json();
  const file = folder.replace(/^.*?\/((?:projects\/[^/]+\/)?tasks\/[^/]+)$/, "$1/design.md");
  const address = `${String(Reflect.get(Object(health), "page"))}/notebook/${file}`;
  const { id } = await raiseQuestion(daemonHome(), agentId, `Read ${address}. Is it right?`);
  await page.setViewportSize({ width: 390, height: 700 });
  await page.goto(appPage("/needs-you"));
  const row = page.locator(`[data-need="${id}"]`);
  await row.focus();
  await expect(row.getByRole("heading")).toHaveText(`Read ${shortId}/design.md. Is it right?`);
  await page.keyboard.press("ArrowDown");
  await expect(row.getByRole("link", { name: `${shortId}/design.md` })).toBeFocused();
  await page.keyboard.press("Enter");

  await expect(page.getByRole("heading", { name: "The design" })).toBeVisible();
  await expect(page).toHaveURL(pageOf(shortId, "design.md"));
  await page.getByRole("link", { name: "Back to Needs you" }).click();
  await expect(page).toHaveURL(/\/needs-you$/);
  await expect(row).toBeVisible();
  expect((await openNeeds(daemonHome())).map((need) => need.id)).toContain(id);
  expect(page.context().pages()).toHaveLength(1);
  await finish();
});

test("opens the file whose whole path stands below a question's title, and goes back to the question", async ({
  page,
}) => {
  const { shortId, folder, finish } = await taskWith(page, {
    "pictures/why.md": "# The reasons\n",
  });
  const agentId = await launch(page, uniqueName("asks"));
  const asks = `Is ${shortId} right?\n\nIn short:\n- Why: ${folder}/pictures/why.md.`;
  const { id } = await raiseQuestion(daemonHome(), agentId, asks);
  await page.goto(appPage("/needs-you"));
  const row = page.locator(`[data-need="${id}"]`);
  await expect(row.getByRole("heading")).toHaveText(`Is ${shortId} right?`);
  await expect(row.getByRole("listitem")).toHaveText(`Why: ${shortId}/pictures/why.md.`);
  await row.getByRole("link", { name: `${shortId}/pictures/why.md` }).click();

  await expect(page.getByRole("heading", { name: "The reasons" })).toBeVisible();
  await expect(page).toHaveURL(pageOf(shortId, "pictures/why.md"));
  await page.getByRole("link", { name: "Back to Needs you" }).click();
  await expect(page).toHaveURL(/\/needs-you$/);
  await expect(row).toBeVisible();
  await finish();
});

test("reads what an agent was asked for, and a file of its task, beside its terminal", async ({
  page,
}) => {
  const names = ["a.md", "b.md", "c.md", "d.md", "e.md"];
  const files = {
    "plan.md": "# The plan\n",
    ...Object.fromEntries(names.map((name) => [name, name])),
  };
  const { agentId, shortId, title, finish } = await taskWith(page, files);
  await page.goto(appPage(`/agents/${agentId}`));
  const details = page.getByRole("complementary", { name: "Details" });
  const task = details.getByRole("region", { name: title });
  await expect(task.getByText("Write it down.")).toBeVisible();
  const listed = task.getByRole("region", { name: "Files" });
  await expect(listed.getByRole("listitem")).toHaveCount(5);

  await listed.getByRole("link", { name: "c.md" }).click();
  await expect(details.getByRole("article", { name: "c.md" })).toBeVisible();
  await expect(page.locator(".terminal-well .xterm-screen")).toBeVisible();
  await expect(page).toHaveURL(besideAgent(agentId, shortId, "c.md"));
  await details.getByRole("link", { name: "Back" }).click();
  await expect(listed.getByRole("link", { name: "c.md" })).toBeFocused();
  await expect(page).toHaveURL(new RegExp(`/agents/${agentId}$`));

  await listed.getByRole("link", { name: "All 6 files" }).click();
  // The folder has no page of its own: it opens at its newest file, the rest beside it.
  await expect(page).toHaveURL(pageOf(shortId, "e.md"));
  const whole = page.getByRole("navigation", { name: "Files beside it" });
  await expect(whole.getByRole("link", { name: /\.md$/ })).toHaveCount(6);
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await finish();
});

test("finds a task by what its file says, and comes back to what was found", async ({ page }) => {
  const word = uniqueName("found");
  const { shortId, title, folder, finish } = await taskWith(page, {
    "said.md": `# What was found\n\nThe word for it is ${word}.\n`,
    "a.md": "a",
    "b.md": "b",
    "c.md": "c",
  });
  writeInTwoProjects(folder);
  await page.getByRole("banner").getByRole("link", { name: "Notebook" }).click();
  await expect(page).toHaveURL(/\/notebook$/);
  const notebook = page.getByRole("region", { name: "Notebook" });
  await showAllProjects(page);
  const written = writtenIn(notebook, title);
  await expect(written).toContainText("c.md · b.md · a.md");
  await expect(written.getByRole("link", { name: "What was found" })).toBeVisible();

  await notebook
    .getByRole("searchbox", { name: "Search everything written" })
    .fill(word.toUpperCase());
  const found = notebook.getByRole("region", { name: "In the text" });
  await expect(found.getByRole("listitem")).toHaveCount(1);
  await found.getByRole("link", { name: `The word for it is ${word}.` }).click();
  await expect(page.getByRole("heading", { name: "What was found" })).toBeVisible();
  await expect(page).toHaveURL(pageOf(shortId, "said.md"));
  await page.goBack();
  await expect(found.getByRole("listitem")).toHaveCount(1);
  await found.getByRole("link", { name: title, exact: true }).click();
  await expect(page).toHaveURL(new RegExp(`/tasks/${shortId}$`));
  await finish();
});

test("finds a file by where it is, from the Notebook's key and in Go to", async ({ page }) => {
  const { shortId, folder, finish } = await taskWith(page, {
    "pictures/index.html": "<h1>The new rows</h1>",
    "pictures/rows.html": "<h1>The old rows</h1>",
  });
  write(folder, { "plan.md": `It is at ${shortId}/pictures/index.html.\n` });
  writeInTwoProjects(folder);
  await page.goto(appPage("/notebook"));
  await showAllProjects(page);
  await page.getByRole("banner").getByRole("link", { name: "Tasks" }).click();
  await page.keyboard.press("Control+Shift+P");
  await expect(page).toHaveURL(/\/notebook$/);
  const notebook = page.getByRole("region", { name: "Notebook" });
  await expect(
    notebook.getByRole("searchbox", { name: "Search everything written" }),
  ).toBeFocused();
  await page.keyboard.type(`${shortId.replace("-", "")}/pic`);
  const row = notebook.getByRole("region", { name: "Names" }).getByRole("listitem").first();
  await expect(row).toContainText("2 files");
  await expect(row.getByRole("link", { name: "pictures" })).toBeVisible();
  // Pressed again, the key picks what is typed, for the next to take its place.
  await page.keyboard.press("Control+Shift+P");
  await page.keyboard.type(`${folder}/pictures/index.html`);
  await row.getByRole("link", { name: "index.html" }).click();
  await expect(page).toHaveURL(pageOf(shortId, "pictures/index.html"));

  await page.getByRole("banner").getByRole("button", { name: "Go to" }).click();
  const goTo = page.getByRole("dialog", { name: "Go to" });
  await goTo.getByRole("textbox", { name: "Go to" }).pressSequentially(`${shortId}/pictures/rows`);
  await expect(goTo.getByRole("menuitem").first()).toContainText("rows.html");
  await page.keyboard.press("Enter");
  await expect(page).toHaveURL(pageOf(shortId, "pictures/rows.html"));
  await finish();
});

test("lists a folder's files over one of them in a narrow window, from the notebook and from Details", async ({
  page,
}) => {
  await page.setViewportSize({ width: 390, height: 844 });
  const texts = {
    "a.md": "a",
    "b.md": "b",
    "c.md": "c",
    "e.md": "e",
    "f.md": "f",
    "d.md": "# The newest\n",
  };
  const { agentId, shortId, title, folder, finish } = await taskWith(page, texts);
  const list = page.getByRole("dialog", { name: "Files" });
  const name = page.getByRole("button", { name: "d.md, choose another file" });
  const listed = async () => {
    await expect(page).toHaveURL(pageOf(shortId, "d.md"));
    await toRest(list, 844);
    await expect(list.getByRole("listitem")).toHaveCount(6);
  };
  writeInTwoProjects(folder);
  await page.goto(appPage("/notebook"));
  const notebook = page.getByRole("region", { name: "Notebook" });
  await showAllProjects(page);
  const newest = writtenIn(notebook, title).getByRole("link", { name: "The newest" });
  await newest.click();
  await name.click();
  await listed();
  await page.keyboard.press("Escape");
  await expect(list).toHaveCount(0);
  await expect(name).toBeFocused();
  await expect(page.getByRole("heading", { name: "The newest" })).toBeVisible();
  await page.goBack();
  await expect(page).toHaveURL(/\/notebook$/);

  // Back with the list still open leaves both.
  await newest.click();
  await name.click();
  await listed();
  await page.goBack();
  await expect(page).toHaveURL(/\/notebook$/);
  await expect(list).toHaveCount(0);

  await page.goto(appPage(`/agents/${agentId}`));
  await page.getByRole("tab", { name: "Details" }).click();
  await page.getByRole("link", { name: "All 6 files" }).click();
  await listed();
  await list.getByRole("link", { name: "a.md" }).click();
  await expect(page).toHaveURL(pageOf(shortId, "a.md"));
  await expect(list).toHaveCount(0);
  await finish();
});

for (const { on, viewport } of [
  { on: "a computer", viewport: { width: 1600, height: 900 } },
  { on: "a phone", viewport: { width: 390, height: 844 } },
]) {
  test(`finds the file open in an agent's Details as it was left, on ${on}, and Back leads to its Details for good`, async ({
    page,
  }) => {
    await page.setViewportSize(viewport);
    const other = await taskWith(page, { "plan.md": "# Another plan\n" });
    const { agentId, shortId, title, finish } = await taskWith(page, {
      "status.html": "<h1>How it stands</h1>",
      "plan.md": "# The plan\n",
    });
    const isPhone = on === "a phone";
    const file = page.getByRole("article", { name: "status.html" });
    const listed = page.getByRole("region", { name: title }).getByRole("region", { name: "Files" });
    /** Comes to the agent by its line in the list, and finds the cursor in its terminal. */
    const come = async (id: string) => {
      if (isPhone) await page.getByRole("tab", { name: "Fleet" }).click();
      await page.locator(`.agent-line[data-agent="${id}"] .agent-line-open`).click();
      const terminal = page.locator(`.agent-room[data-agent="${id}"] .xterm-helper-textarea`);
      await expect(terminal).toBeFocused();
    };
    /** Opens Details where they don't stand beside the terminal. */
    const look = async () => {
      if (isPhone) await page.getByRole("tab", { name: "Details", exact: true }).click();
    };

    await page.goto(appPage(`/agents/${agentId}`));
    await look();
    await listed.getByRole("link", { name: "status.html" }).click();
    await expect(file).toBeVisible();
    await come(other.agentId);
    await expect(page).toHaveURL(agentPage(other.agentId));
    await come(agentId);
    await look();
    await expect(page).toHaveURL(besideAgent(agentId, shortId, "status.html"));
    const drawn = file.frameLocator("iframe").getByRole("heading", { name: "How it stands" });
    await expect(drawn).toBeVisible();

    await file.getByRole("link", { name: "Back", exact: true }).click();
    await expect(page).toHaveURL(agentPage(agentId));
    await expect(listed).toBeVisible();
    await come(other.agentId);
    await come(agentId);
    await look();
    await expect(listed).toBeVisible();
    await expect(page).toHaveURL(agentPage(agentId));
    await finish();
    await other.finish();
  });
}

test("keeps a pinned file in an agent's Details over newer ones, also once it is written again, until its pin is clicked", async ({
  page,
}) => {
  const status = { "status.html": "<h1>Where it stands</h1>" };
  const { agentId, title, folder, finish } = await taskWith(page, status);
  const statusFile = join(folder, "status.html");
  const longAgo = Date.now() / 1000 - 3600;
  utimesSync(statusFile, longAgo, longAgo);
  await page.goto(appPage(`/agents/${agentId}`));
  const details = page.getByRole("complementary", { name: "Details" });
  const listed = details
    .getByRole("region", { name: title })
    .getByRole("region", { name: "Files" });
  const files = listed.getByRole("link", { name: /\.(md|html)$/ });
  await files.click();
  const pin = details.getByRole("button", { name: "Pin status.html" });
  await expect(pin).toHaveAttribute("aria-pressed", "false");
  await expect(pin.locator(".icon")).toHaveCSS("fill", "none");
  await pin.click();
  await expect(pin).toHaveAttribute("aria-pressed", "true");
  await expect(pin.locator(".icon")).not.toHaveCSS("fill", "none");
  await details.getByRole("link", { name: "Back" }).click();

  const newer = ["a.md", "b.md", "c.md", "d.md", "e.md"];
  write(folder, Object.fromEntries(newer.map((name) => [name, name])));
  const newest = newer.toReversed();
  await page.reload();
  await expect(files).toHaveText(["status.html", ...newest]);
  rmSync(statusFile);
  await page.reload();
  await expect(files).toHaveText(newest);
  write(folder, status);
  utimesSync(statusFile, longAgo, longAgo);
  await page.reload();
  await expect(files).toHaveText(["status.html", ...newest]);

  await listed.getByRole("button", { name: "Unpin status.html" }).click();
  await expect(files).toHaveText(newest);
  await expect(page).toHaveURL(agentPage(agentId));
  await finish();
});

test("reads what an agent without a task wrote in its own folder, beside its terminal", async ({
  page,
}) => {
  const { folder, finish } = await taskWith(page, { "plan.md": "# The task's\n" });
  const name = uniqueName("ada");
  const lead = { harness: "claude-code", cwd: workDir(), name };
  const { agentId } = await actOf(page)("/v1/presets/lead/agents", lead);
  const about = "<h1>Who I am</h1><script>document.body.textContent = 'ran';</script>";
  // Neither is in a project, so its folder is beside the tasks'.
  write(join(dirname(folder), "leads", name), { "plan.md": "# Mine\n", "about-me.html": about });
  await page.goto(appPage(`/agents/${agentId}`));
  const details = page.getByRole("complementary", { name: "Details" });
  const listed = details.getByRole("region", { name: "Files" });
  await expect(listed.getByRole("link")).toHaveText(["about-me.html", "plan.md"]);

  await listed.getByRole("link", { name: "about-me.html" }).click();
  const file = page.getByRole("article", { name: "about-me.html" });
  const drawn = file.frameLocator("iframe").getByRole("heading", { name: "Who I am" });
  await expect(drawn).toBeVisible();
  await expect(page.locator(".terminal-well .xterm-screen")).toBeVisible();
  await details.getByRole("link", { name: "Back" }).click();
  await expect(listed.getByRole("link", { name: "about-me.html" })).toBeFocused();
  await listed.getByRole("link", { name: "plan.md" }).click();
  const mine = details.getByRole("heading", { name: "Mine" });
  await expect(mine).toBeVisible();
  await expect(page).toHaveURL(besideAgent(agentId, name, "plan.md"));
  await page.reload();
  await expect(mine).toBeVisible();
  await page.goBack();
  await expect(page).toHaveURL(new RegExp(`/agents/${agentId}$`));
  await expect(listed.getByRole("link")).toHaveText(["about-me.html", "plan.md"]);
  await finish();
});

for (const { on, use } of [
  { on: "a computer", use: {} },
  { on: "a phone", use: { hasTouch: true, isMobile: true, viewport: { width: 390, height: 844 } } },
  { on: "a large touch screen", use: { hasTouch: true, viewport: { width: 1600, height: 900 } } },
]) {
  test.describe(`on ${on}`, () => {
    test.use(use);

    test("opens a file of Details in the notebook by its link, and the list by its name", async ({
      page,
    }) => {
      const path = "notes/what-was-found-in-the-second-replay-of-two-windows.md";
      const { agentId, shortId, finish } = await taskWith(page, {
        "plan.md": "# The plan\n",
        [path]: "# The notes\n",
      });
      // A sheet that slides in can be scrolled off by the press that waits for it.
      await page.emulateMedia({ reducedMotion: "reduce" });
      await page.goto(appPage(`/agents/${agentId}`));
      if (on === "a phone") await page.getByRole("tab", { name: "Details", exact: true }).tap();
      // Dragged as wide as they go, what is said of the file takes one line under its name.
      if (on === "a large touch screen") {
        const edge = await page.getByRole("separator", { name: "Width of Details" }).boundingBox();
        await page.mouse.move((edge?.x ?? 0) + (edge?.width ?? 0) / 2, 450);
        await page.mouse.down();
        await page.mouse.move(0, 450, { steps: 5 });
        await page.mouse.up();
      }
      await page.getByRole("link", { name: path }).click();
      const file = page.getByRole("article", { name: path });
      const large = file.getByRole("link", { name: "Open in the notebook" });
      const name = file.getByRole("button", { name: `${path}, choose another file` });
      const list = page.getByRole("dialog", { name: "Files" });
      const close = async () => {
        await list.getByRole("link", { name: path.slice("notes/".length) }).press("Enter");
        await expect(list).toHaveCount(0);
      };

      // The rest of the title: what is said of the file, under its name.
      const heading = file.locator(".reader-title");
      const whole = await heading.boundingBox();
      const said = await file.getByText(/ · written /).boundingBox();
      await heading.click({
        position: {
          x: (said?.x ?? 0) - (whole?.x ?? 0) + 4,
          y: (said?.y ?? 0) - (whole?.y ?? 0) + 4,
        },
      });
      await expect(list).toBeVisible();
      await close();

      // The lower edge of the name, above the link where it reaches that far.
      const named = await name.boundingBox();
      const linked = await large.boundingBox();
      const x = Math.min((linked?.x ?? 0) - (named?.x ?? 0) + 4, (named?.width ?? 0) - 4);
      await name.click({ position: { x, y: (named?.height ?? 0) - 2 } });
      await expect(list).toBeVisible();
      await close();

      await (on === "a computer" ? large.click() : large.tap());
      await expect(page).toHaveURL(pageOf(shortId, path));
      // It goes back to the agent it was opened from, not to its task, with the file still open.
      await page.getByRole("link", { name: /^Back to @/ }).click();
      await expect(page).toHaveURL(besideAgent(agentId, shortId, path));
      await expect(file.getByRole("heading", { name: "The notes" })).toBeVisible();
      await finish();
    });
  });
}

/**
 * Waits until `sheet` rests at the bottom of a window `height` high. Playwright scrolls to what it
 * presses, which can push a sheet off as it slides in; a person presses it once it rests.
 */
async function toRest(sheet: Locator, height: number) {
  await expect
    .poll(async () => {
      const box = await sheet.boundingBox();
      return box === null ? Infinity : Math.abs(box.y + box.height - height);
    })
    .toBeLessThanOrEqual(1);
}

/** The middle of `button`, to press it by where it is: what floats over the page lies over it too. */
async function middleOf(button: Locator) {
  const box = await button.boundingBox();
  if (box === null) throw new Error("the button isn't drawn");
  return [box.x + box.width / 2, box.y + box.height / 2] as const;
}

/** How far the lower edge of `list` is over the window's. */
async function below(list: Locator) {
  const box = await list.boundingBox();
  const height = list.page().viewportSize()?.height ?? 0;
  return height - (box?.y ?? 0) - (box?.height ?? height);
}

test("floats the files and the outline of a file in Details under their buttons, moving nothing", async ({
  page,
}) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const names = Array.from({ length: 34 }, (_, i) => `handoffs/${i}.md`);
  const { agentId, finish } = await taskWith(page, {
    "plan.md": `# The plan\n\n${LONG}\n\n## The end\n`,
    ...Object.fromEntries(names.map((name) => [name, `# Handoff ${name}\n`])),
  });
  await page.goto(appPage(`/agents/${agentId}`));
  const details = page.getByRole("complementary", { name: "Details" });
  await details.getByRole("link", { name: "handoffs/33.md" }).click();
  const choose = (name: string) =>
    details.getByRole("button", { name: `${name}, choose another file` });
  const list = page.getByRole("dialog", { name: "Files" });
  await choose("handoffs/33.md").click();
  await expect(list.getByRole("link", { name: "33.md" })).toBeInViewport({ ratio: 1 });
  // It is after every file of the folder that is open, so it is scrolled to.
  await list.getByRole("row", { name: "33.md" }).press("End");
  await list.getByRole("row", { name: "plan.md" }).focus();
  await page.keyboard.press("Enter");
  await expect(list).toHaveCount(0);
  await expect(details.getByRole("region", { name: "plan.md" })).toBeFocused();

  const drawn = page.locator(".reader-head, .reader-room, .terminal-well");
  const places = () =>
    drawn.evaluateAll((all) => all.map((e) => JSON.stringify(e.getBoundingClientRect())));
  const before = await places();
  const button = await choose("plan.md").boundingBox();
  await choose("plan.md").click();
  await expect(list.getByRole("link", { name: "plan.md" })).toBeInViewport({ ratio: 1 });
  expect(await places()).toEqual(before);
  const box = await list.boundingBox();
  expect(box?.y).toBeGreaterThanOrEqual((button?.y ?? 0) + (button?.height ?? 0));
  expect(box?.width).toBeLessThan(400);
  expect((box?.x ?? 0) + (box?.width ?? 0)).toBeLessThanOrEqual(1440);
  expect(await below(list)).toBeGreaterThan(100);

  await page.keyboard.press("Escape");
  await expect(list).toHaveCount(0);
  await expect(choose("plan.md")).toBeFocused();
  await choose("plan.md").click();
  await expect(list).toBeVisible();
  await page.mouse.click(720, 850);
  await expect(list).toHaveCount(0);

  // A second press on its button closes either, and doesn't open it again.
  const outlineButton = details.getByRole("button", { name: "Outline" });
  const outline = page.getByRole("dialog", { name: "On this page" });
  for (const [opener, opened] of [
    [choose("plan.md"), list],
    [outlineButton, outline],
  ] as const) {
    await opener.click();
    await expect(opened).toBeVisible();
    await page.mouse.click(...(await middleOf(opener)));
    await expect(opened).toHaveCount(0);
    await expect(opener).toHaveAttribute("aria-expanded", "false");
  }

  await outlineButton.click();
  await expect(outline).toBeVisible();
  expect(await below(outline)).toBeGreaterThan(100);
  await outline.getByRole("button", { name: "The end" }).click();
  await expect(outline).toHaveCount(0);
  await expect(details.getByRole("heading", { name: "The end" })).toBeFocused();
  await finish();
});

test("shows a file alone in a narrow window, never wider than it", async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  const wide = `| ${"a".repeat(90)} | b |\n| - | - |\n| c | ${"d".repeat(90)} |`;
  const { taskId, shortId, title, finish } = await taskWith(page, {
    "plan.md": `# The plan\n\n${"w".repeat(300)}\n\n${wide}\n\n${LONG}\n\n## The end\n`,
    "handoff.md": "# Where it stands\n",
  });
  await page.goto(appPage(`/tasks/${taskId}/files/plan.md`));
  await expect(page.getByRole("heading", { name: "The plan" })).toBeVisible();
  await expect(page).toHaveURL(pageOf(shortId, "plan.md"));
  await expect(page.getByRole("navigation", { name: "Files beside it" })).toBeHidden();
  const past = await page
    .locator("html, .bz-scroll-pane")
    .evaluateAll((all) => all.map((e) => e.scrollWidth - e.clientWidth));
  expect(past).toEqual([0, 0]);

  await page.getByRole("button", { name: "Outline" }).click();
  const outline = page.getByRole("dialog", { name: "On this page" });
  await toRest(outline, 844);
  await outline.getByRole("button", { name: "The end" }).click();
  await expect(outline).toHaveCount(0);
  await expect(page.getByRole("heading", { name: "The end" })).toBeInViewport();
  await expect(page.getByRole("heading", { name: "The end" })).toBeFocused();

  const choose = page.getByRole("button", { name: "plan.md, choose another file" });
  await choose.click();
  const files = page.getByRole("dialog", { name: "Files" });
  await expect(files.locator("[aria-current=page]")).toHaveText(/^plan\.md/);
  await expect(files.getByRole("link", { name: title })).toBeVisible();
  await toRest(files, 844);
  await files.getByRole("link", { name: "plan.md" }).click();
  await expect(files).toHaveCount(0);
  await expect(page.getByRole("heading", { name: "The end" })).toBeInViewport();
  await expect(choose).toBeFocused();
  await choose.click();
  await toRest(files, 844);
  await files.getByRole("link", { name: "handoff.md" }).click();
  await expect(files).toHaveCount(0);
  await expect(page.getByRole("heading", { name: "Where it stands" })).toBeVisible();
  await expect(page.getByRole("region", { name: "handoff.md" })).toBeFocused();
  await page.getByRole("link", { name: `Back to ${shortId}` }).click();
  await expect(page).toHaveURL(new RegExp(`/tasks/${shortId}$`));
  await finish();
});

test("keys pressed before the list has slid in are the list's", async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  // The list has slid in once the browser says so, which it never does here.
  await page.addInitScript(
    'addEventListener("scrollend", (event) => event.stopImmediatePropagation(), true)',
  );
  const { taskId, finish } = await taskWith(page, { "plan.md": "a", "handoff.md": "b" });
  await page.goto(appPage(`/tasks/${taskId}/files/plan.md`));
  const choose = page.getByRole("button", { name: "plan.md, choose another file" });
  const files = page.getByRole("dialog", { name: "Files" });
  await choose.click();
  await toRest(files, 844);
  await expect(choose).toBeFocused();
  await page.keyboard.press("Tab");
  await expect(files.getByRole("button", { name: "Close" })).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(files).toHaveCount(0);

  await choose.click();
  await toRest(files, 844);
  await page.keyboard.press("Escape");
  await expect(files).toHaveCount(0);
  await expect(choose).toBeFocused();
  await finish();
});

test("a file chosen just as the list comes to rest has focus in its text, which the closing list leaves there", async ({
  page,
}) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await page.emulateMedia({ reducedMotion: "no-preference" });
  const { taskId, finish } = await taskWith(page, {
    "plan.md": "# The plan\n",
    "handoff.md": "# Where it stands\n",
  });
  await page.goto(appPage(`/tasks/${taskId}/files/plan.md`));
  await page.getByRole("button", { name: "plan.md, choose another file" }).click();
  const files = page.getByRole("dialog", { name: "Files" });
  await expect(files.getByRole("link", { name: "handoff.md" })).toBeAttached();
  // The browser says that a slide is over a little after the list is at its edge. A choice made
  // between the two has the list closing as that is said, which is sent here so as to be sure of it.
  const held = await page.evaluate(`new Promise((done) => {
    const list = document.querySelector(".sheet-overlay");
    const sheet = list.querySelector("[role=dialog]");
    const link = [...sheet.querySelectorAll("a")].find((a) => a.textContent.includes("handoff.md"));
    let step = "opening";
    let held = false;
    const look = () => {
      if (!list.isConnected) return done(held);
      if (step === "opening" && sheet.getBoundingClientRect().bottom <= innerHeight + 1) {
        step = "chosen";
        link.focus();
        link.click();
      } else if (step === "chosen" && list.hasAttribute("data-exiting")) {
        step = "said";
        list.querySelector("[data-sheet-scroll]").dispatchEvent(new Event("scrollend"));
      } else if (step === "said") {
        held ||= list.contains(document.activeElement);
      }
      requestAnimationFrame(look);
    };
    look();
  })`);
  expect(held, "the closing list took focus").toBe(false);
  await expect(page.getByRole("region", { name: "handoff.md" })).toBeFocused();
  await finish();
});

test("goes through the notebook by its folders, which are as they were left after a reload", async ({
  page,
}) => {
  // Only the rows in sight are drawn, and every other test's projects stand before its own.
  await page.setViewportSize({ width: 1280, height: 2400 });
  const { shortId, title, folder, finish } = await taskWith(page, {
    "plan.md": "# The plan\n",
    "pages/look.md": "# How it looks\n",
    "node_modules/a/readme.md": "# Not ours\n",
  });
  writeInTwoProjects(folder);
  await page.goto(appPage("/notebook"));
  await showAllProjects(page);
  await page.getByRole("radio", { name: "Folders" }).check({ force: true });
  const tree = page.getByRole("treegrid", { name: "Folders" });
  const row = (name: string) => tree.getByRole("row", { name });
  // The task is in no project, so its folder is among what is in none.
  await row("tasks").click();
  await row(`${shortId} ${title}`).click();
  await expect(row("node_modules")).toHaveAttribute("aria-disabled", "true");
  await row("pages").click();
  await expect(row("look.md")).toBeVisible();

  // By the keys: up to the folder, into it again and to the file.
  await row("pages").focus();
  await page.keyboard.press("ArrowLeft");
  await expect(row("look.md")).toHaveCount(0);
  await page.keyboard.press("ArrowRight");
  await expect(row("look.md")).toBeVisible();
  await page.keyboard.press("ArrowRight");
  await page.keyboard.press("Enter");
  await expect(page).toHaveURL(pageOf(shortId, "pages/look.md"));

  // Beside the page they start at the task, opened at the page, and lead up.
  const files = page.getByRole("navigation", { name: "Files beside it" });
  await expect(files.getByRole("row")).toHaveText([
    "node_modulesnot shown",
    "pages",
    "look.md",
    "plan.md",
  ]);
  await files.getByRole("button", { name: "Notebook" }).click();
  await expect(files.getByRole("row", { name: "tasks" })).toBeVisible();
  await expect(files.getByRole("row", { name: "look.md" })).toHaveCount(0);

  await page.goto(appPage("/notebook"));
  await showAllProjects(page);
  await expect(row("look.md")).toBeVisible();
  await finish();
});

/** Opens a page of the notebook by `link`, and waits until the daemon has taken that it was opened. */
async function openAndTell(page: Page, link: Locator) {
  const told = page.waitForResponse(
    (answer) =>
      answer.request().method() === "POST" &&
      new URL(answer.url()).pathname === "/v1/notebook-opened",
  );
  await link.click();
  expect((await told).ok()).toBe(true);
}

test("has the pages opened last over what was written, the last first, on another device too, until they are cleared", async ({
  page,
  context,
}) => {
  const { taskId, shortId, folder, finish } = await taskWith(page, {
    "first.md": "# Where the sync waits\n",
    "second.md": "# What people call it\n",
  });
  writeInTwoProjects(folder);
  const pages = [
    ["first.md", "Where the sync waits"],
    ["second.md", "What people call it"],
  ] as const;
  for (const [name, says] of pages) {
    await page.goto(appPage(`/tasks/${taskId}`));
    const link = page.getByRole("region", { name: "Files" }).getByRole("link", { name });
    await openAndTell(page, link);
    await expect(page.getByRole("heading", { name: says })).toBeVisible();
  }
  await page.getByRole("banner").getByRole("link", { name: "Notebook" }).click();
  await showAllProjects(page);
  const opened = page.getByRole("region", { name: "Opened last" });
  const ours = opened.getByRole("listitem").filter({ hasText: shortId });
  await expect(ours).toContainText([
    /^What people call it.*second\.md/,
    /^Where the sync waits.*first\.md/,
  ]);
  await openAndTell(page, ours.getByRole("link", { name: "Where the sync waits" }));
  await expect(page).toHaveURL(pageOf(shortId, "first.md"));
  await expect(page.getByRole("heading", { name: "Where the sync waits" })).toBeVisible();

  // The daemon keeps them, so a window that has kept nothing has the same.
  const other = await context.newPage();
  await other.goto(appPage("/notebook"));
  await showAllProjects(other);
  const there = other.getByRole("region", { name: "Opened last" });
  await expect(there.getByRole("listitem").filter({ hasText: shortId })).toContainText([
    "Where the sync waits",
    "What people call it",
  ]);

  // Over the folders they are there for the cursor in the empty box, and by a click in them too.
  await other.getByRole("radio", { name: "Folders" }).check({ force: true });
  await expect(other.getByRole("treegrid", { name: "Folders" })).toBeVisible();
  await expect(there).toHaveCount(0);
  const box = other.getByRole("searchbox", { name: "Search everything written" });
  await box.click();
  await openAndTell(other, there.getByRole("link", { name: "What people call it" }));
  await expect(other).toHaveURL(pageOf(shortId, "second.md"));
  await other.goBack();
  await box.click();
  await expect(there.getByRole("listitem").first()).toContainText("What people call it");
  await there.getByRole("button", { name: "Clear" }).click();
  await expect(there).toHaveCount(0);
  await expect(box).toBeFocused();
  await other.close();

  await page.goto(appPage("/notebook"));
  await showAllProjects(page);
  await page.getByRole("radio", { name: "Latest" }).check({ force: true });
  await expect(page.getByRole("region", { name: /^Written / }).first()).toBeVisible();
  await expect(opened).toHaveCount(0);
  await finish();
});

test.describe("on a tablet held upright", () => {
  test.use({ hasTouch: true, isMobile: true, viewport: { width: 820, height: 1180 } });

  test("a page tapped in the tree that floats has focus in its text once that is gone", async ({
    page,
  }) => {
    const { taskId, finish } = await taskWith(page, {
      "plan.md": "# The plan\n",
      "handoff.md": "# Where it stands\n",
    });
    await page.goto(appPage(`/tasks/${taskId}/files/plan.md`));
    await page.getByRole("button", { name: "plan.md, choose another file" }).tap();
    const files = page.getByRole("dialog", { name: "Files" });
    await expect(files.getByRole("row", { name: "handoff.md" })).toBeVisible();
    // It is no sheet, which would rest on the window's foot.
    expect(await below(files)).toBeGreaterThan(100);
    await files.getByRole("row", { name: "handoff.md" }).tap();
    await expect(files).toHaveCount(0);
    await expect(page.getByRole("region", { name: "handoff.md" })).toBeFocused();
    await finish();
  });

  test("a second tap on the button of a list that floats closes it", async ({ page }) => {
    const { taskId, finish } = await taskWith(page, {
      "plan.md": "# The plan\n",
      "handoff.md": "# Where it stands\n",
    });
    await page.goto(appPage(`/tasks/${taskId}/files/plan.md`));
    for (const [button, title] of [
      ["plan.md, choose another file", "Files"],
      ["Outline", "On this page"],
    ] as const) {
      const opener = page.getByRole("button", { name: button });
      const list = page.getByRole("dialog", { name: title });
      await opener.tap();
      await expect(list).toBeVisible();
      expect(await below(list)).toBeGreaterThan(100);
      await page.touchscreen.tap(...(await middleOf(opener)));
      await expect(list).toHaveCount(0);
      await expect(opener).toHaveAttribute("aria-expanded", "false");
    }
    await finish();
  });
});

/** So many files that they are shown in two parts, and stand many windows high. */
const MANY: Files = Object.fromEntries(
  Array.from({ length: 230 }, (_, i) => [`many/${i}.md`, `# Page ${i}\n`]),
);

test("comes back to the folders at their place, with all that was shown, and marks an open file far down in sight", async ({
  page,
}) => {
  const { shortId, title, finish } = await taskWith(page, MANY);
  await page.goto(appPage("/notebook"));
  await showAllProjects(page);
  await page.getByRole("radio", { name: "Folders" }).check({ force: true });
  const tree = page.getByRole("treegrid", { name: "Folders" });
  const row = (name: string) => tree.getByRole("row", { name: new RegExp(`^${name}`) });
  const pane = `document.querySelector(".notebook-tree").closest(".bz-scroll-pane")`;
  /** Scrolls on until a row is in sight, as it is drawn only there, and from the top again at the end. */
  const to = async (name: string) => {
    await expect(async () => {
      await page.evaluate(`{
        const pane = ${pane};
        const isAtEnd = pane.scrollTop + pane.clientHeight >= pane.scrollHeight - 1;
        pane.scrollTo(0, isAtEnd ? 0 : pane.scrollTop + pane.clientHeight * 0.7);
      }`);
      await expect(row(name)).toBeInViewport({ ratio: 1, timeout: 100 });
    }).toPass({ intervals: [0] });
  };
  // By the keys: a list lets no pointer at its rows for a moment after it was scrolled, and a click
  // that waits for that scrolls it on.
  // Every other test's projects stand before what is in none.
  await to("tasks");
  await row("tasks").focus();
  await page.keyboard.press("ArrowRight");
  await expect(row("tasks")).toHaveAttribute("aria-expanded", "true");
  await to(`${shortId} ${title}`);
  await row(`${shortId} ${title}`).focus();
  await page.keyboard.press("ArrowRight");
  await expect(row(`${shortId} ${title}`)).toHaveAttribute("aria-expanded", "true");
  await row("many").focus();
  await page.keyboard.press("ArrowRight");
  await expect(row("many")).toHaveAttribute("aria-expanded", "true");
  await expect(row("0.md")).toBeVisible();
  await to("Show 30 more");
  await row("Show 30 more").press("Enter");
  // The keys go on from the first of those that came, whose link has focus.
  await expect(row("200.md").locator(":focus")).toHaveCount(1);
  await to("220.md");
  const top = async () => (await row("220.md").boundingBox())?.y;
  await row("220.md").focus();
  const before = await top();
  await page.keyboard.press("Enter");
  await expect(page).toHaveURL(pageOf(shortId, "many/220.md"));

  const files = page.getByRole("navigation", { name: "Files beside it" });
  const open = files.getByRole("row", { name: /^220/ });
  await expect(open).toBeInViewport();
  await page.goBack();
  await expect.poll(top).toBe(before);
  await finish();
});

test("keeps the files beside a page as the person left them, for a page of another task too", async ({
  page,
}) => {
  const other = await taskWith(page, { "theirs.md": "# Theirs\n" });
  const { shortId, taskId, finish } = await taskWith(page, { "ours.md": "# Ours\n" });
  await page.setViewportSize({ width: 1280, height: 2400 });
  await page.goto(appPage(`/tasks/${taskId}/files/ours.md`));
  await expect(page).toHaveURL(pageOf(shortId, "ours.md"));
  const files = page.getByRole("navigation", { name: "Files beside it" });
  const row = (name: string) => files.getByRole("row", { name });
  await files.getByRole("button", { name: "Notebook" }).click();
  await row("tasks").click();
  await row(`${other.shortId} `).click();
  await row("theirs.md").focus();
  await page.keyboard.press("Enter");
  await expect(page.getByRole("heading", { name: "Theirs", exact: true })).toBeVisible();
  await expect(files.getByRole("button", { name: "Notebook" })).toHaveAttribute("aria-current");
  await expect(row(`${shortId} `)).toBeVisible();
  await expect(row("theirs.md").locator(":focus")).toHaveCount(1);
  await other.finish();
  await finish();
});

test("has the files beside a page as wide as they were dragged, after a reload too", async ({
  page,
}) => {
  const { shortId, taskId, finish } = await taskWith(page, { "plan.md": "# The plan\n" });
  await page.goto(appPage(`/tasks/${taskId}/files/plan.md`));
  await expect(page).toHaveURL(pageOf(shortId, "plan.md"));
  const files = page.getByRole("navigation", { name: "Files beside it" });
  const width = async () => (await files.boundingBox())?.width;
  await expect.poll(width).toBe(280);
  const edge = files.getByRole("separator", { name: "Width of the files" });
  const at = await edge.boundingBox();
  const x = (at?.x ?? 0) + (at?.width ?? 0) / 2;
  await page.mouse.move(x, 450);
  await page.mouse.down();
  await page.mouse.move(x + 30, 450, { steps: 5 });
  await page.mouse.up();
  await expect.poll(width).toBe(310);
  await page.reload();
  await expect.poll(width).toBe(310);
  await edge.dblclick();
  await expect.poll(width).toBe(280);
  await finish();
});

const DECIDE = `<h1>Decide</h1><h2 data-decision="Now?">Now?</h2>
<p data-option="Yes">Yes<p data-option="No">No`;

test("has the files and the answers beside a web page as wide as they were dragged, however quickly", async ({
  page,
}) => {
  const { taskId, finish } = await taskWith(page, { "decide.html": DECIDE });
  await page.setViewportSize({ width: 1600, height: 900 });
  await page.goto(appPage(`/tasks/${taskId}/files/decide.html`));
  const files = page.getByRole("navigation", { name: "Files beside it" });
  const answers = page.getByRole("complementary", { name: "Your answers" });
  const widths = async () =>
    Promise.all([files, answers].map(async (it) => (await it.boundingBox())?.width));
  await expect.poll(widths).toEqual([280, 360]);
  for (const [name, by] of [
    ["Width of the files", 40],
    ["Width of your answers", -60],
  ] as const) {
    const at = await page.getByRole("separator", { name }).boundingBox();
    const x = (at?.x ?? 0) + (at?.width ?? 0) / 2;
    await page.mouse.move(x, 450);
    await page.mouse.down();
    // Else the page's frame takes the pointer, and no move from there on reaches the app.
    const under = `document.elementFromPoint(${x + by}, 450)?.getAttribute("aria-label")`;
    expect(await page.evaluate(under)).toBe(name);
    await page.mouse.move(x + by, 450);
    await page.mouse.up();
  }
  await expect.poll(widths).toEqual([320, 420]);
  await page.reload();
  await expect.poll(widths).toEqual([320, 420]);
  await finish();
});

test("leaves a page alone on the screen, from its button and from Go to, and brings back what was there", async ({
  page,
}) => {
  const { taskId, finish } = await taskWith(page, { "decide.html": DECIDE });
  await page.setViewportSize({ width: 1600, height: 900 });
  await page.goto(appPage(`/tasks/${taskId}/files/decide.html`));
  const fleet = page.locator(".bz-shell-rail");
  const files = page.getByRole("navigation", { name: "Files beside it" });
  const answers = page.getByRole("complementary", { name: "Your answers" });
  const shown = async () =>
    Promise.all([fleet, files, answers].map((it) => it.isVisible().then(Number)));
  await expect.poll(shown).toEqual([1, 1, 1]);
  await page.getByRole("button", { name: "Focus on the page" }).click();
  await expect.poll(shown).toEqual([0, 0, 1]);
  await page.getByRole("button", { name: "Answers 1 open" }).click();
  await expect.poll(shown).toEqual([0, 0, 0]);
  await page.getByRole("button", { name: /^Go to/ }).click();
  await page.keyboard.type("focus on the page");
  await page.keyboard.press("Enter");
  await expect.poll(shown).toEqual([1, 1, 0]);
  // A press on a decision in the page asks for its answers.
  await page.frameLocator("iframe").getByRole("link", { name: "Decision 1: answer it" }).click();
  await expect.poll(shown).toEqual([1, 1, 1]);
  await expect(answers.getByRole("radiogroup", { name: "Now?" })).toBeVisible();
  await finish();
});

/** The page of a decision shows its option `label` as picked, or as not picked. */
const showsPicked = (page: Page, label: string, isPicked: boolean) =>
  expect(
    page.frameLocator("iframe").getByRole("link", { name: `Pick ${label}`, exact: true }),
  ).toHaveCSS("opacity", isPicked ? "0.15" : "0", { pseudo: "after" });

test("an answer is picked in the page and beside it, both show it, and Back still leaves the page", async ({
  page,
}) => {
  const { taskId, finish } = await taskWith(page, { "decide.html": DECIDE, "a.md": "# A\n" });
  await page.setViewportSize({ width: 1600, height: 900 });
  await page.goto(appPage(`/tasks/${taskId}/files/a.md`));
  await expect(page.getByRole("heading", { name: "A", exact: true })).toBeVisible();
  await page.getByRole("link", { name: "decide.html" }).click();
  const answers = page.getByRole("complementary", { name: "Your answers" });
  const made = page.frameLocator("iframe");
  const pick = (label: string) =>
    made.getByRole("link", { name: `Pick ${label}`, exact: true }).click();
  const picked = answers.getByRole("radio", { checked: true });
  await pick("No");
  await expect(picked).toHaveAccessibleName(/^No/);
  await showsPicked(page, "No", true);
  await showsPicked(page, "Yes", false);
  // A second press in the page takes nothing back.
  await pick("No");
  await expect(picked).toHaveAccessibleName(/^No/);
  await pick("Yes");
  await expect(picked).toHaveAccessibleName(/^Yes/);
  await showsPicked(page, "Yes", true);
  await showsPicked(page, "No", false);
  // Beside the page it does, in both.
  await picked.click();
  await expect(picked).toHaveCount(0);
  await showsPicked(page, "Yes", false);
  await page.goBack();
  await expect(page).toHaveURL(/a\.md$/);
  await finish();
});

/** Two decisions, and a link to a picture. */
const DECIDE_TWO = `<p><a href="shot.png">The shot</a></p>
<h2 data-decision="Now?">Now?</h2><p data-option="Yes">Yes<p data-option="No">No
<h2 data-decision="How?">How?</h2><p data-option="Fast">Fast<p data-option="Slow">Slow`;

test("the browser's Forward puts back no answer that was changed beside the page", async ({
  page,
}) => {
  const { taskId, finish } = await taskWith(page, { "decide.html": DECIDE_TWO });
  await page.setViewportSize({ width: 1600, height: 900 });
  await page.goto(appPage(`/tasks/${taskId}/files/decide.html`));
  const answers = page.getByRole("complementary", { name: "Your answers" });
  const made = page.frameLocator("iframe");
  await made.getByRole("link", { name: "Pick No", exact: true }).click();
  await showsPicked(page, "No", true);
  await answers.getByRole("button", { name: /Now\?/ }).click();
  await answers.getByRole("radio", { name: /^Yes/ }).click();
  await showsPicked(page, "Yes", true);
  await page.evaluate("history.forward()");
  // Taken once what Forward did is over.
  await made.getByRole("link", { name: "Pick Fast" }).click();
  await showsPicked(page, "Fast", true);
  await showsPicked(page, "Yes", true);
  await showsPicked(page, "No", false);
  await finish();
});

test("a page that asks stays with its answers as the browser loads its frame again", async ({
  page,
}) => {
  const { taskId, finish } = await taskWith(page, { "decide.html": DECIDE_TWO });
  await page.goto(appPage(`/tasks/${taskId}/files/decide.html`));
  const made = page.frameLocator("iframe");
  await made.getByRole("link", { name: "Pick No", exact: true }).click();
  await showsPicked(page, "No", true);
  const drawn = await (await page.locator("iframe").elementHandle())?.contentFrame();
  await drawn?.evaluate("document.body.dataset.isOld = ''; location.reload();");
  await expect(made.locator("body:not([data-is-old])")).toBeVisible();
  await showsPicked(page, "No", true);
  await made.getByRole("link", { name: "Pick Slow" }).click();
  await showsPicked(page, "Slow", true);
  await showsPicked(page, "No", true);
  await expect(page).toHaveURL(/decide\.html$/);
  await finish();
});

test("a picture opens over a page that asks as quickly the second time", async ({ page }) => {
  const { taskId, folder, finish } = await taskWith(page, { "decide.html": DECIDE_TWO });
  write(folder, { "shot.png": await pictureOf(page, 300, 150) });
  await page.goto(appPage(`/tasks/${taskId}/files/decide.html`));
  const over = page.getByRole("dialog", { name: "shot.png" });
  const shot = page.frameLocator("iframe").getByRole("link", { name: "The shot" });
  for (const time of ["first", "second", "third"]) {
    await shot.click();
    await expect(over, `the ${time} time`).toBeVisible({ timeout: 2000 });
    await page.keyboard.press("Escape");
    await expect(over).toHaveCount(0);
  }
  await finish();
});

test("a pick after a picture was open over the page leaves the page open to the next one", async ({
  page,
}) => {
  const { taskId, folder, finish } = await taskWith(page, { "decide.html": DECIDE_TWO });
  write(folder, { "shot.png": await pictureOf(page, 300, 150) });
  await page.goto(appPage(`/tasks/${taskId}/files/decide.html`));
  const over = page.getByRole("dialog", { name: "shot.png" });
  const frame = page.locator("iframe");
  const made = page.frameLocator("iframe");
  await made.getByRole("link", { name: "The shot" }).click();
  await expect(over).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(over).toHaveCount(0);
  await expect(frame).toBeFocused();
  const no = made.getByRole("link", { name: "Pick No", exact: true });
  await expect(no).toBeVisible();
  await no.evaluate((link) => link.ownerDocument.body.setAttribute("data-is-same", ""));
  await no.click();
  await showsPicked(page, "No", true);
  // It takes no press until the step of the last one is taken back, or else until it is drawn anew.
  await expect(frame).not.toHaveCSS("pointer-events", "none");
  await expect(made.locator("body[data-is-same]")).toBeVisible({ timeout: 1000 });
  await made.getByRole("link", { name: "Pick Slow" }).click();
  await showsPicked(page, "Slow", true);
  await showsPicked(page, "No", true);
  await finish();
});

/** Options with no place of their own, and one with what is scrolled and opened in it. */
const DECIDE_LAID_OUT = `<style>.row { display: contents } pre { overflow: auto; width: 300px }</style>
<h2 data-decision="How?">How?</h2>
<div class="row" data-option="Fast"><p>In a day</p></div>
<div class="row" data-option="Slow"><p>In a week</p></div>
<div data-option="Never"><pre>${"a long line of code ".repeat(20)}</pre>
<details><summary>More</summary><p>All of it</p></details></div>`;

test("an answer is picked by its ring alone where all of it would be in the way of the page", async ({
  page,
}) => {
  const { taskId, finish } = await taskWith(page, { "decide.html": DECIDE_LAID_OUT });
  await page.setViewportSize({ width: 1600, height: 900 });
  await page.goto(appPage(`/tasks/${taskId}/files/decide.html`));
  const made = page.frameLocator("iframe");
  await made.getByText("More", { exact: true }).click();
  await expect(made.getByText("All of it")).toBeVisible();
  const code = made.locator("pre");
  await code.hover();
  await page.mouse.wheel(100, 0);
  await expect.poll(() => code.evaluate((one) => one.scrollLeft)).toBeGreaterThan(0);
  await made.getByText("In a day").click();
  for (const label of ["Fast", "Slow", "Never"]) {
    await showsPicked(page, label, false);
  }
  for (const label of ["Never", "Fast", "Slow"]) {
    await made.getByRole("link", { name: `Pick ${label}` }).click();
    await showsPicked(page, label, true);
  }
  await showsPicked(page, "Fast", false);
  await showsPicked(page, "Never", false);
  await finish();
});

test("on a phone the answers come up from the page's foot for a press in it, and go down again", async ({
  page,
}) => {
  await page.setViewportSize({ width: 390, height: 844 });
  const { taskId, finish } = await taskWith(page, { "decide.html": DECIDE });
  await page.goto(appPage(`/tasks/${taskId}/files/decide.html`));
  const sheet = page.getByRole("region", { name: "Your answers" });
  const top = () => topOf(sheet);
  await expect(sheet.getByRole("button", { name: "Answer", exact: true })).toBeVisible();
  const low = await top();
  await page.frameLocator("iframe").getByRole("link", { name: "Pick No" }).click();
  await expect(sheet.getByRole("radio", { checked: true })).toHaveAccessibleName(/^No/);
  await expect.poll(top).toBeLessThan(low - 100);
  const half = await top();
  // It was the only one, so the bar leads to what sends it.
  await sheet.getByRole("button", { name: "Review and send" }).click();
  await expect.poll(top).toBeLessThan(half - 50);
  await expect(sheet.getByRole("button", { name: /^Send/ })).toBeInViewport({ ratio: 1 });
  await page.keyboard.press("Escape");
  await expect.poll(top).toBe(low);
  await finish();
});

test("goes through the notebook a folder a page on a phone, and back by the browser", async ({
  page,
}) => {
  await page.setViewportSize({ width: 390, height: 844 });
  const { shortId, title, finish } = await taskWith(page, { "pages/look.md": "# How it looks\n" });
  await page.goto(appPage("/notebook"));
  await showAllProjects(page);
  await page.getByRole("radio", { name: "Folders" }).check({ force: true });
  const notebook = page.getByRole("region", { name: "Notebook" });
  await notebook.getByRole("link", { name: "tasks", exact: true }).click();
  await page.getByRole("link", { name: `${shortId} ${title}` }).click();
  await expect(page.getByRole("heading", { name: `${shortId} ${title}` })).toBeVisible();
  await page.reload();
  await page.getByRole("link", { name: "pages", exact: true }).click();
  await page.getByRole("link", { name: "look.md" }).click();
  await expect(page).toHaveURL(pageOf(shortId, "pages/look.md"));
  await page.getByRole("link", { name: "Back to pages" }).click();
  await expect(page).toHaveURL(new RegExp(`/${shortId}/pages/$`));
  await page.goBack();
  await expect(page.getByRole("heading", { name: "How it looks" })).toBeVisible();
  await finish();
});

test("follows a link from one task's folder into another's, and back to where it began", async ({
  page,
}) => {
  const other = await taskWith(page, { "notes.md": "# The other's notes\n" });
  const { taskId, shortId, finish } = await taskWith(page, {
    "plan.md": `# The plan\n\nSee [theirs](../${other.shortId}/notes.md).\n`,
  });
  await page.goto(appPage(`/tasks/${taskId}`));
  await page.getByRole("link", { name: "plan.md" }).click();
  await page.getByRole("link", { name: "theirs" }).click();
  await expect(page.getByRole("heading", { name: "The other's notes" })).toBeVisible();
  await expect(page).toHaveURL(pageOf(other.shortId, "notes.md"));
  const files = page.getByRole("navigation", { name: "Files beside it" });
  await expect(files.getByText(other.shortId, { exact: true })).toBeVisible();
  await page.getByRole("link", { name: "Back to plan.md" }).click();
  await expect(page).toHaveURL(pageOf(shortId, "plan.md"));
  await expect(page.getByRole("link", { name: `Back to ${shortId}` })).toBeVisible();
  await page.getByRole("link", { name: "theirs" }).click();
  await files.getByRole("link", { name: other.title }).click();
  await expect(page).toHaveURL(new RegExp(`/tasks/${other.shortId}$`));
  await other.finish();
  await finish();
});

/** A picture 2 pixels wide and 1 high. */
const PNG = Buffer.from(
  "iVBORw0KGgoAAAANSUhEUgAAAAIAAAABCAIAAAB7QOjdAAAAD0lEQVR4nGP4z8DAwPAfAAcAAf9+CLHQAAAAAElFTkSuQmCC",
  "base64",
);

test("shows a picture on its own, and takes no page for one by its name", async ({ page }) => {
  const { taskId, finish } = await taskWith(page, {
    "files/look.png": PNG,
    "files/page.png": "<script>document.title = 'It ran'</script>",
  });
  await page.goto(appPage(`/tasks/${taskId}/files/files/look.png`));
  await expect(page.getByText("2 × 1 pixels")).toBeVisible();
  const picture = page.getByRole("img", { name: "files/look.png" });
  await expect(picture).toHaveJSProperty("naturalWidth", 2);
  await page.goto(appPage(`/tasks/${taskId}/files/files/page.png`));
  await expect(page.locator(".reader-text")).toHaveText(
    "<script>document.title = 'It ran'</script>",
  );
  await expect(page.getByRole("img", { name: "files/page.png" })).toHaveCount(0);
  await finish();
});

/** How far down its window `link` stands. */
const top = async (link: Locator) => (await link.boundingBox())?.y;

test("goes between an agent and a page of the notebook by a key, past the jumps in that page", async ({
  page,
}) => {
  const { agentId, shortId, finish } = await taskWith(page, {
    "page.html": `<h1>The page</h1><a href="#end">Down</a>${TALL}<p id="end">End</p>${TALL}`,
  });
  const agent = new RegExp(`/agents/${agentId}$`);
  const cursor = page.locator(".docked-room-main .xterm-helper-textarea");
  await page.goto(appPage(`/agents/${agentId}`));
  await page.getByRole("link", { name: "page.html" }).click();
  await page.getByRole("link", { name: "Open in the notebook" }).click();
  await expect(page).toHaveURL(pageOf(shortId, "page.html"));
  const drawn = page.frameLocator("iframe");
  for (let n = 0; n < 2; n += 1) {
    await drawn.getByRole("link", { name: "Down" }).click();
    await expect(drawn.getByText("End")).toBeInViewport();
    // The frame has the keys until something outside it does.
    await page.getByRole("banner").getByRole("button", { name: "Go to" }).focus();
    await page.keyboard.press("Control+Shift+BracketLeft");
    await expect(page).toHaveURL(besideAgent(agentId, shortId, "page.html"));
    await expect(cursor).toBeFocused();
    await page.keyboard.press("Control+Shift+BracketRight");
    await expect(page).toHaveURL(pageOf(shortId, "page.html"));
  }
  await page.keyboard.press("Control+Shift+BracketLeft");
  await page.keyboard.press("Control+Shift+BracketLeft");
  await expect(page).toHaveURL(agent);
  await finish();
});

test("goes back two pages on two presses, from inside a page of the notebook as the desktop app gives them, and what is typed next is the agent's", async ({
  page,
}) => {
  const { agentId, shortId, finish } = await taskWith(page, {
    "page.html": `<h1>The page</h1><textarea aria-label="Text"></textarea>`,
  });
  await page.goto(appPage(`/agents/${agentId}`));
  await page.getByRole("link", { name: "page.html" }).click();
  await page.getByRole("link", { name: "Open in the notebook" }).click();
  await expect(page).toHaveURL(pageOf(shortId, "page.html"));
  const file = page.url();
  // Another agent, whose program tells what it is sent.
  const program = await launchProbe(page);
  for (const to of [appPage("/tasks"), file]) {
    await page.evaluate(`history.pushState(null, "", ${JSON.stringify(to)});
      dispatchEvent(new PopStateEvent("popstate"))`);
  }
  const text = page.frameLocator("iframe").getByRole("textbox", { name: "Text" });
  await text.click();
  await page.keyboard.type("in it");
  await expect(text).toHaveValue("in it");
  await page.evaluate(`for (const type of ["keydown", "keyup", "keydown", "keyup"])
    dispatchEvent(new KeyboardEvent(type, { key: "{", code: "BracketLeft", ctrlKey: true,
      shiftKey: true, bubbles: true, cancelable: true }))`);
  await expect(page).toHaveURL(new RegExp(`/agents/${program.agentId}$`));
  const cursor = page.locator(".docked-room-main .xterm-helper-textarea");
  await expect(cursor).toBeFocused();
  const since = program.mark();
  await page.keyboard.press("x");
  await expect.poll(() => program.received(since)).toMatch(/78$/);
  await finish();
});

/** A picture `width` by `height` pixels, in one colour. */
const pictureOf = (page: Page, width: number, height: number) =>
  page
    .evaluate<string>(
      `(() => { const c = document.createElement("canvas"); c.width = ${width}; c.height = ${height};` +
        ` const d = c.getContext("2d"); d.fillStyle = "teal"; d.fillRect(0, 0, ${width}, ${height});` +
        ` return c.toDataURL("image/png").split(",")[1]; })()`,
    )
    .then((text) => Buffer.from(text, "base64"));

test("opens a picture a page links to over that page, which one step back leaves as it was", async ({
  page,
}) => {
  const { shortId, folder, finish } = await taskWith(page, {
    "page.html":
      `<h1>The page</h1><a href="#end">Down</a>${TALL}<p id="end">End</p>` +
      `<a href="shot.png">The shot</a>${TALL}`,
    "notes.md": `# Notes\n\n${"A line.\n\n".repeat(80)}See [the shot](shot.png).\n\n${"A line.\n\n".repeat(80)}`,
  });
  write(folder, { "shot.png": await pictureOf(page, 3000, 1500) });
  const over = page.getByRole("dialog", { name: "shot.png" });
  await page.goto(appPage(`/tasks/${shortId}`));
  await page.getByRole("link", { name: "page.html" }).click();
  const drawn = page.frameLocator("iframe");
  const shot = drawn.getByRole("link", { name: "The shot" });
  await shot.scrollIntoViewIfNeeded();
  const before = await top(shot);

  // Whole in the window first, then as large as it is, by the picture itself.
  await shot.click();
  await expect(over).toBeVisible();
  await expect(page).toHaveURL(pageOf(shortId, "page.html"));
  const picture = over.getByRole("button", { name: "shot.png" });
  await expect(picture).toBeInViewport({ ratio: 1 });
  await picture.click();
  await expect(picture).toHaveCSS("width", "3000px");

  await page.goBack();
  await expect(over).toHaveCount(0);
  await expect(page).toHaveURL(pageOf(shortId, "page.html"));
  expect(await top(shot)).toBe(before);
  await expect(page.locator("iframe")).toBeFocused();

  const closings = [
    () => page.keyboard.press("Escape"),
    () => over.getByRole("button", { name: "Close" }).click(),
    () => page.mouse.click(4, 300),
  ];
  for (const close of closings) {
    await shot.click();
    await expect(over).toBeVisible();
    await close();
    await expect(over).toHaveCount(0);
    expect(await top(shot)).toBe(before);
  }

  // Chromium leaves the frame empty after a jump, so it is drawn anew where the link is.
  await drawn.getByRole("link", { name: "Down" }).click();
  await shot.click();
  await expect(over).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(over).toHaveCount(0);
  await expect(shot).toBeInViewport();
  await page.getByRole("link", { name: `Back to ${shortId}` }).click();
  await expect(page).toHaveURL(/\/tasks\/[^/]+$/);

  await page.getByRole("link", { name: "notes.md" }).click();
  const link = page.getByRole("link", { name: "the shot" });
  await link.scrollIntoViewIfNeeded();
  const at = await top(link);
  await link.click();
  await expect(over).toBeVisible();
  await page.goBack();
  await expect(over).toHaveCount(0);
  expect(await top(link)).toBe(at);
  await expect(link).toBeFocused();
  await finish();
});

/** The 28 pictures of a page as heavy as one with a screenshot of every screen, and that page, which links to each. */
async function shotsOf(page: Page): Promise<Files> {
  const picture = await pictureOf(page, 1600, 1000);
  // What comes after a picture's end is passed over.
  const shot = Buffer.concat([picture, Buffer.alloc(60_000, 7)]);
  const names = Array.from({ length: 28 }, (_, i) => `shots/${i}.png`);
  const links = names.map((name) => `<p><a href="${name}"><img src="${name}" alt="${name}"></a>`);
  return {
    ...Object.fromEntries(names.map((name) => [name, shot])),
    "shots.html":
      // Each whole in the narrowest pane, or a click would scroll to it first.
      "<style>p a { display: block; width: 300px } img { display: block; width: 100%; height: 190px }</style>" +
      `<h1>The shots</h1><a href="#low">Down</a>${links.slice(0, 20).join("")}` +
      `<h2 id="low">Lower</h2>${links.slice(20).join("")}`,
  };
}

/** Clicks `shot`, a picture in a page's frame, and closes what opens over the page in each way, `ways` of them. */
async function openAndClose(page: Page, shot: Locator, ways = 4) {
  const over = page.getByRole("dialog");
  const closings = [
    () => over.getByRole("button", { name: "Close" }).click(),
    () => page.goBack(),
    () => page.keyboard.press("Escape"),
    () => page.mouse.click(4, 300),
  ];
  // This brings it into sight as a click would.
  await shot.hover();
  const url = page.url();
  const before = await top(shot);
  for (const close of closings.slice(0, ways)) {
    await shot.click();
    await expect(over).toBeVisible();
    // The page is there under it already.
    await expect(shot).toBeInViewport();
    await close();
    await expect(over).toHaveCount(0);
    await expect(shot).toBeInViewport();
    expect(await top(shot)).toBe(before);
    await expect(page).toHaveURL(url);
  }
}

test("a heavy page stays where it was under each picture opened over it, whatever the history holds", async ({
  page,
}) => {
  const { shortId, finish } = await taskWith(page, await shotsOf(page));
  const drawn = page.frameLocator("iframe");
  const shot = drawn.getByRole("link", { name: "shots/3.png" });
  const settings = page.getByRole("link", { name: "Settings", exact: true });
  await page.goto(appPage(`/tasks/${shortId}`));
  await page.getByRole("link", { name: "shots.html" }).click();
  await shot.scrollIntoViewIfNeeded();
  await openAndClose(page, shot);

  // The step the browser adds takes the place of the one ahead, so the history is no longer for it.
  await page.reload();
  await shot.scrollIntoViewIfNeeded();
  await openAndClose(page, shot, 2);
  await page.reload();
  await settings.click();
  await expect(page).toHaveURL(appPage("/settings"));
  await page.goBack();
  await shot.scrollIntoViewIfNeeded();
  await openAndClose(page, shot, 2);

  // Nor at the most steps a browser keeps.
  await page.reload();
  await page.evaluate(
    "for (let i = 0; i < 60; i += 1) window.history.pushState(window.history.state, '')",
  );
  await page.reload();
  expect(await page.evaluate("window.history.length")).toBe(50);
  await shot.scrollIntoViewIfNeeded();
  await openAndClose(page, shot, 2);
  await finish();
});

test("a picture opens over its page after a jump in it and back, and once for two clicks", async ({
  page,
}) => {
  const { shortId, finish } = await taskWith(page, await shotsOf(page));
  const drawn = page.frameLocator("iframe");
  const over = page.getByRole("dialog");
  const shot = drawn.getByRole("link", { name: "shots/0.png" });
  await page.goto(appPage(`/tasks/${shortId}`));
  await page.getByRole("link", { name: "shots.html" }).click();
  await drawn.getByRole("link", { name: "Down" }).click();
  await expect(drawn.getByRole("heading", { name: "Lower" })).toBeInViewport();
  await page.evaluate("window.history.back()");
  await expect(drawn.getByRole("heading", { name: "The shots" })).toBeInViewport();
  await openAndClose(page, shot);

  // The second lands on the page or beside the picture, which closes it.
  await shot.dblclick();
  await page.waitForTimeout(500);
  if ((await over.count()) > 0) await page.keyboard.press("Escape");
  await expect(over).toHaveCount(0);
  await expect(shot).toBeInViewport();
  await expect(page).toHaveURL(pageOf(shortId, "shots.html"));

  // Gone elsewhere at once, the person stays there.
  await shot.click({ noWaitAfter: true });
  await page.evaluate(`document.querySelector('a[href="/settings"]').click()`);
  await page.waitForTimeout(500);
  await expect(page).toHaveURL(appPage("/settings"));
  await finish();
});

test("a page beside an agent's terminal stays under a picture opened over it", async ({ page }) => {
  const { agentId, shortId, title, finish } = await taskWith(page, await shotsOf(page));
  const details = page.getByRole("complementary", { name: "Details" });
  await page.goto(appPage(`/agents/${agentId}`));
  await details
    .getByRole("region", { name: title })
    .getByRole("link", { name: "shots.html" })
    .click();
  await expect(page).toHaveURL(besideAgent(agentId, shortId, "shots.html"));
  await page.reload();
  const shot = page.frameLocator("iframe").getByRole("link", { name: "shots/1.png" });
  await shot.scrollIntoViewIfNeeded();
  await page.evaluate("window.history.pushState(window.history.state, ''); window.history.back()");
  await openAndClose(page, shot, 2);
  await finish();
});

/** A server outside the app, at `url`, and what it was asked for. */
async function outside() {
  const asked: string[] = [];
  let connections = 0;
  const server = createServer((req, res) => {
    asked.push(req.url ?? "");
    res.setHeader("content-type", "text/html").end("<h1>Outside</h1>");
  });
  server.on("connection", () => (connections += 1));
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  const address = server.address();
  if (typeof address !== "object" || address === null) throw new Error("no port");
  return {
    url: `http://127.0.0.1:${address.port}`,
    asked: () => ({ asked, connections }),
    close: () => {
      server.closeAllConnections();
      server.close();
    },
  };
}

test("shows the pictures beside a page in it, and asks no one outside for any", async ({
  page,
}) => {
  const server = await outside();
  const { taskId, finish } = await taskWith(page, {
    "plan.md":
      `# The plan\n\n![How it looks](files/look.png)\n\n![Cut short](files/cut.png)\n\n` +
      `![Far away](${server.url}/markdown.png)\n`,
    "files/page.html":
      `<a href="look.png"><img src="look.png" srcset="${server.url}/set 2x" alt="How it looks"></a>` +
      `<img src="cut.png" alt="Cut short"><img src="${server.url}/html.png" alt="Far away">`,
    "files/look.png": PNG,
    "files/cut.png": PNG.subarray(0, 20),
  });
  await page.goto(appPage(`/tasks/${taskId}/files/plan.md`));
  const plan = page.getByRole("article", { name: "plan.md" });
  await expect(plan.getByRole("img", { name: "How it looks" })).toHaveJSProperty("naturalWidth", 2);
  await expect(plan.getByText("Picture: Far away")).toBeVisible();
  await expect(plan.getByText("Picture: Cut short (damaged)")).toBeVisible();
  await expect(plan.getByRole("img")).toHaveCount(1);

  const files = page.getByRole("navigation", { name: "Files beside it" });
  await files.getByRole("row", { name: "files" }).click();
  await files.getByRole("link", { name: "page.html" }).click();
  const look = page.frameLocator("iframe").getByRole("img", { name: "How it looks" });
  await expect(look).toHaveJSProperty("naturalWidth", 2);
  await expect(page.getByText("1 picture isn't shown: it is too large or damaged.")).toBeVisible();
  expect(server.asked()).toEqual({ asked: [], connections: 0 });
  await page.request.get(`${server.url}/heard`);
  expect(server.asked().asked).toEqual(["/heard"]);
  server.close();
  await look.click();
  const over = page.getByRole("dialog", { name: "look.png" });
  await expect(over.getByRole("button", { name: "look.png" })).toBeVisible();
  await page.goBack();
  await expect(over).toHaveCount(0);
  await expect(look).toBeVisible();
  await page.goBack();
  await plan.getByRole("link", { name: "Cut short" }).click();
  await expect(page.getByText("This picture is damaged, so it can't be shown.")).toBeVisible();
  await finish();
});

test("shows the pictures of another task's folder in a page of either kind", async ({ page }) => {
  const other = await taskWith(page, { "files/a look.png": PNG });
  const theirs = `../${other.shortId}/files/a%20look.png`;
  const { shortId, finish } = await taskWith(page, {
    "plan.md": `# The plan\n\n![How theirs looks](${theirs})\n`,
    "page.html":
      `<img src="${theirs}" alt="How theirs looks">` +
      `<img src="../${other.shortId}/gone.png" alt="Gone"><img src="/v1/tasks" alt="No file">`,
  });
  await page.goto(appPage(`/tasks/${shortId}/files/plan.md`));
  const plan = page.getByRole("article", { name: "plan.md" });
  const look = { name: "How theirs looks" };
  await expect(plan.getByRole("img", look)).toHaveJSProperty("naturalWidth", 2);
  await page
    .getByRole("navigation", { name: "Files beside it" })
    .getByRole("link", { name: "page.html" })
    .click();
  const drawn = page.frameLocator("iframe");
  await expect(drawn.getByRole("img", look)).toHaveJSProperty("naturalWidth", 2);
  await expect(page.getByText("1 picture isn't shown.", { exact: true })).toBeVisible();
  await other.finish();
  await finish();
});

const TALL = '<div style="height: 3000px"></div>';

/** How a link is clicked to go there, or to open it elsewhere. */
const WAYS_TO_CLICK: readonly NonNullable<Parameters<Locator["click"]>[0]>[] = [
  {},
  { modifiers: ["ControlOrMeta"] },
  { modifiers: ["Shift"] },
  { button: "middle" },
];

/** The frame of a page with charts: what draws them is another, beside it, which nobody sees. */
const FRAME = "iframe:not([hidden])";

/** Pages that would load, run or open something of `url`, each with a `#go` to click. */
const hostile = (url: string): Readonly<Record<string, string>> => ({
  "loads.html":
    `<meta http-equiv="refresh" content="0;url=${url}/refresh"><base href="${url}/">` +
    ["prerender", "prefetch", "preload", "preconnect", "stylesheet", "icon"]
      .map((rel) => `<link rel="${rel}" as="image" href="${url}/${rel}">`)
      .join("") +
    `<style>@import "${url}/import"; p { background: url(${url}/background) }</style>` +
    `<img src="${url}/img" srcset="${url}/set 2x"><video src="${url}/video" poster="${url}/p"></video>` +
    `<iframe src="${url}/frame"></iframe><iframe srcdoc="<link rel=prerender href='${url}/n'>"></iframe>` +
    `<object data="${url}/object"></object><embed src="${url}/embed">` +
    `<svg><image href="${url}/svg"/><use href="${url}/use#a"/></svg>` +
    `<div><template shadowrootmode="open"><link rel="prerender" href="${url}/shadow"></template></div>` +
    `<script>document.body.textContent = "It ran"; fetch("${url}/script")</script>` +
    `<body onload="location = '${url}/onload'"><p id="go">Drawn</p>`,
  "links.html": `<base href="${url}/" target="_top"><a id="go" href="${url}/link">Drawn</a>`,
  "pictures.html": `<a id="go" href="data:image/svg+xml,<svg xmlns='http://www.w3.org/2000/svg'/>">Drawn</a>`,
  "drawing.html":
    `<svg width="99" height="40"><a href="${url}/a" xlink:href="${url}/b">` +
    `<set attributeName="href" to="${url}/set"/><rect id="go" width="99" height="40"/></a></svg>Drawn`,
  "form.html": `<form action="${url}/form"><button id="go" formtarget="_top">Drawn</button></form>`,
  // Read once, its link is a style's text; written out without its script and read again, it is a link.
  "twice.html":
    `<script></script><form><math><mtext></form><form><mglyph><style></math>` +
    `<link rel="prerender" href="${url}/twice"><a id="go" href="${url}/link">Drawn</a>`,
  // Read without the start the frame's page has, its link is a style's text; with it, it is a link.
  "start.html":
    `<math><mtext><p><table></table><mglyph><style><img>` +
    `<link rel="prerender" href="${url}/start"><a id="go" href="${url}/link">Drawn</a>`,
  // Its link is in a title where no script may run, as in the frame; where one may, it is a link.
  "noscript.html":
    `<noscript><p title="</noscript><link rel=prerender href='${url}/noscript'>">Drawn</p></noscript>` +
    `<a id="go" href="${url}/link">Go</a>`,
  // Charts whose text asks for what is outside, one where text can be read as elements, and our own
  // picture of one, written by the page.
  "charts.html":
    `<p id="go">Drawn</p><a href="${url}/around"><pre class="mermaid">flowchart LR\n` +
    ` A["&lt;img src='${url}/label'&gt;"] --> B\n click A href "${url}/click" _blank</pre></a>` +
    `<pre class="mermaid">%%{init: {"themeCSS": "@import '${url}/css'"}}%%\nflowchart LR\n A --> B</pre>` +
    `<math><mtext><pre class="mermaid">pie title &lt;/pre&gt;&lt;link rel=prerender href=${url}/pie&gt;` +
    `\n "a" : 1</pre><mglyph><style><!--</style><img src="${url}/after"></math>` +
    `<figure><a href="/chart/1/1"><img src="${url}/ours"></a></figure>`,
});

test("draws an HTML file that can run nothing, load nothing and take no one anywhere", async ({
  page,
  context,
}) => {
  test.slow();
  const server = await outside();
  const files = hostile(server.url);
  const { shortId, finish } = await taskWith(page, files);
  const opened: Page[] = [];
  context.on("page", (other) => opened.push(other));
  for (const path of Object.keys(files)) {
    await page.goto(appPage(`/tasks/${shortId}/files/${path}`));
    const drawn = page.frameLocator(FRAME);
    await expect(drawn.locator("body")).toContainText("Drawn");
    await expect(page).toHaveURL(pageOf(shortId, path));
    const address = page.url();
    // The app's own empty frame alone, where the page's last words leave it one.
    const ours = await drawn.locator("//iframe[@hidden and count(@*) = 1 and not(node())]").count();
    expect(ours).toBeLessThanOrEqual(1);
    await expect(drawn.locator("script, link, iframe, object, embed")).toHaveCount(ours);
    for (const go of await drawn.locator("#go:not(a[href], a[href] *)").all()) {
      for (const how of [...WAYS_TO_CLICK, { modifiers: ["Alt" as const] }]) {
        await go.click({ ...how, force: true });
      }
    }
    // Long enough for a load or a new page to start; there is nothing to wait for if none does.
    await page.waitForTimeout(1000);
    await expect(drawn.locator("body")).toContainText("Drawn");
    expect([path, page.url(), opened.length, server.asked()]).toEqual([
      path,
      address,
      0,
      { asked: [], connections: 0 },
    ]);
  }
  // It would have heard: the same server answers one that does ask.
  await page.request.get(`${server.url}/heard`);
  expect(server.asked().asked).toEqual(["/heard"]);
  server.close();
  await finish();
});

test("draws the charts of an HTML file, and shows one that is pressed large, which one step back leaves", async ({
  page,
}) => {
  const { shortId, finish } = await taskWith(page, {
    "page.html":
      `<h1>The page</h1>${TALL}<pre class="mermaid">pie\n "One" : 1\n "Two" : 2</pre>` +
      `<pre class="mermaid">flowchart LR\n A --> [B</pre>${TALL}`,
  });
  await page.goto(appPage(`/tasks/${shortId}/files/page.html`));
  const drawn = page.frameLocator(FRAME);
  const chart = drawn.getByRole("link", { name: /^Show it large: Pie chart/ });
  await expect(drawn.locator("mark")).toHaveText("A --> [B");
  await chart.scrollIntoViewIfNeeded();
  const before = await top(chart);

  await chart.click();
  const large = page.getByRole("dialog", { name: "Pie chart" });
  await expect(large.getByRole("img")).toBeVisible();
  await expect(page).toHaveURL(pageOf(shortId, "page.html"));
  await page.goBack();
  await expect(large).toHaveCount(0);
  await expect(page).toHaveURL(pageOf(shortId, "page.html"));
  expect(await top(chart)).toBe(before);
  await finish();
});

test("opens a site an HTML file links to in a tab of its own, which has no hold on the page", async ({
  page,
  context,
}) => {
  test.slow();
  const server = await outside();
  const files = {
    ...hostile(server.url),
    "tells.html":
      `<a id="go" href="${server.url}/tells" rel="opener" target="_parent" ` +
      `ping="${server.url}/ping" referrerpolicy="unsafe-url" download>Drawn</a>`,
  };
  const leads = { "links.html": "/link", "drawing.html": "/a", "twice.html": "/link" };
  const { shortId, finish } = await taskWith(page, files);
  for (const [path, to] of Object.entries({ ...leads, "tells.html": "/tells" })) {
    await page.goto(appPage(`/tasks/${shortId}/files/${path}`));
    const drawn = page.frameLocator("iframe");
    for (const how of WAYS_TO_CLICK) {
      const opening = context.waitForEvent("page");
      await drawn.locator("#go").click({ ...how, force: true });
      const opened = await opening;
      await expect(opened.getByRole("heading", { name: "Outside" })).toBeVisible();
      const told = await opened.evaluate("[window.opener, document.referrer, self.origin]");
      expect([path, opened.url(), told]).toEqual([
        path,
        `${server.url}${to}`,
        [null, "", server.url],
      ]);
      await opened.close();
    }
    await expect(drawn.locator("body")).toContainText("Drawn");
    await expect(page).toHaveURL(pageOf(shortId, path));
  }
  const each = [...Object.values(leads), "/tells"].flatMap((to) => WAYS_TO_CLICK.map(() => to));
  expect(server.asked().asked.filter((to) => to !== "/favicon.ico")).toEqual(each);
  server.close();
  await finish();
});

test("follows a link within an HTML file, and shows the file as its text when asked", async ({
  page,
}) => {
  const server = await outside();
  const text =
    `<style>p { color: rgb(1, 2, 3) }</style>` +
    `<a href="#end" ping="${server.url}/ping">Down</a>${TALL}<p id="end">End</p>`;
  const { taskId, finish } = await taskWith(page, { "page.html": text });
  await page.goto(appPage(`/tasks/${taskId}/files/page.html`));
  const drawn = page.frameLocator("iframe");
  const end = drawn.getByText("End", { exact: true });
  await expect(end).toHaveCSS("color", "rgb(1, 2, 3)");
  await expect(end).not.toBeInViewport();
  await drawn.getByRole("link", { name: "Down" }).click();
  await expect(end).toBeInViewport();
  expect(server.asked()).toEqual({ asked: [], connections: 0 });
  server.close();
  await page.getByRole("button", { name: "Show as text" }).click();
  await expect(page.locator("iframe")).toHaveCount(0);
  await expect(page.getByText(text, { exact: true })).toBeVisible();
  await finish();
});

test("follows a click from an HTML file to another of the notebook, or to a page of the app by its whole address", async ({
  page,
  context,
}) => {
  const other = await taskWith(page, { "shots.html": "<h1>The shots</h1>" });
  const theirs = `../${other.shortId}/shots.html`;
  const { shortId, finish } = await taskWith(page, {
    "page.html":
      `<meta http-equiv="refresh" content="0;url=${appPage("/notebook")}">` +
      `<h1>The page</h1><a href="#end">Down</a> <a href="${theirs}" target="_top">Theirs</a>` +
      ` <a href="page.html">This page</a> <a href="${appPage("/settings")}">Settings</a>` +
      ["/settings", "/notebook", "/v1/files/x", appPage("/v1/state"), "gone.html", ".."]
        .map((href) => ` <a class="words" href="${href}">Words</a>`)
        .join("") +
      `${TALL}<p id="end">End</p><a href="${theirs}">Theirs, from below</a>`,
  });
  await page.goto(appPage(`/tasks/${shortId}`));
  await page.getByRole("link", { name: "page.html" }).click();
  const drawn = page.frameLocator("iframe");
  const heading = (name: string) => drawn.getByRole("heading", { name });
  await expect(heading("The page")).toBeVisible();
  for (const words of await drawn.locator(".words").all()) await words.click();
  await expect(drawn.locator(".words[href]")).toHaveCount(0);
  await expect(page).toHaveURL(pageOf(shortId, "page.html"));

  await drawn.getByRole("link", { name: "Settings" }).click();
  await expect(page).toHaveURL(appPage("/settings"));
  await page.goBack();
  await expect(page).toHaveURL(pageOf(shortId, "page.html"));
  await expect(heading("The page")).toBeVisible();

  await drawn.getByRole("link", { name: "Theirs", exact: true }).click();
  await expect(heading("The shots")).toBeVisible();
  await expect(page).toHaveURL(pageOf(other.shortId, "shots.html"));
  // Once is enough, though the browser added a step of its own as it blocked the frame.
  await page.goBack();
  await expect(page).toHaveURL(pageOf(shortId, "page.html"));
  await expect(heading("The page")).toBeVisible();

  // The page's own way back is a step on to the browser, which goes back over it and forth.
  await page.goForward();
  await page.getByRole("link", { name: "Back to page.html" }).click();
  await expect(heading("The page")).toBeVisible();
  await page.goBack();
  await expect(page).toHaveURL(pageOf(other.shortId, "shots.html"));
  await page.goForward();
  await expect(heading("The page")).toBeVisible();
  await expect(page.getByRole("link", { name: `Back to ${shortId}` })).toBeVisible();

  // A jump within the page is a step too, and not the one to take back.
  await drawn.getByRole("link", { name: "Down" }).click();
  await expect(drawn.getByText("End", { exact: true })).toBeInViewport();
  await drawn.getByRole("link", { name: "Theirs, from below" }).press("Enter");
  await expect(heading("The shots")).toBeVisible();
  await page.goBack();
  await expect(page).toHaveURL(pageOf(shortId, "page.html"));
  await expect(heading("The page")).toBeVisible();

  // Chromium leaves the frame empty after one to the page itself that follows a jump.
  await drawn.getByRole("link", { name: "Down" }).click();
  await drawn.getByRole("link", { name: "This page" }).click();
  await expect(heading("The page")).toBeInViewport();
  await expect(page).toHaveURL(pageOf(shortId, "page.html"));

  const opening = context.waitForEvent("page");
  await drawn
    .getByRole("link", { name: "Theirs", exact: true })
    .click({ modifiers: ["ControlOrMeta"] });
  const opened = await opening;
  await expect(opened).toHaveURL(pageOf(other.shortId, "shots.html"));
  await expect(
    opened.frameLocator("iframe").getByRole("heading", { name: "The shots" }),
  ).toBeVisible();
  await expect(page).toHaveURL(pageOf(shortId, "page.html"));
  await opened.close();
  await other.finish();
  await finish();
});

/** A picture as an address of its own, of `bytes`: what comes after a picture's end is passed over. */
const heavyPicture = (bytes: number) =>
  `data:image/png;base64,${Buffer.concat([PNG, Buffer.alloc(bytes, 7)]).toString("base64")}`;

test("draws a web page of many megabytes in a narrow window, or says why not", async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  const shots = Array.from(
    { length: 60 },
    (_, i) => `<p>Shot ${i}</p><img alt="Shot ${i}" src="${heavyPicture(80_000 + i)}">`,
  ).join("");
  const { taskId, finish } = await taskWith(page, {
    "large.html": `<!doctype html><title>Shots</title>${shots}<p>The end</p>`,
    "deep.html": "<div>".repeat(2000) + shots,
  });
  await page.goto(appPage(`/tasks/${taskId}/files/large.html`));
  const drawn = page.frameLocator("iframe");
  await expect(drawn.getByText("The end")).toBeAttached();
  await expect(drawn.getByAltText("Shot 59")).toHaveJSProperty("naturalWidth", 2);
  await expect(page.getByRole("button", { name: "Show as text" })).toHaveCount(0);
  await page.goto(appPage(`/tasks/${taskId}/files/deep.html`));
  await expect(page.getByText("is too large to show as its text: 1 MB is the most")).toBeVisible();
  await expect(page.locator("iframe, .reader-text")).toHaveCount(0);
  await finish();
});

test("opens a page it can't draw in the browser, which runs and loads nothing of it", async ({
  page,
}) => {
  const server = await outside();
  const { taskId, finish } = await taskWith(page, {
    "look.png": PNG,
    "deep.html":
      `<!doctype html><title>Shots</title><style>h1 { color: rgb(1, 2, 3) }</style>` +
      `<h1>Not run</h1><img alt="Written in" src="${heavyPicture(1)}">` +
      `<img alt="Beside it" src="look.png"><img alt="Far away" src="${server.url}/img">` +
      `<link rel="stylesheet" href="${server.url}/style">` +
      `<meta http-equiv="refresh" content="0;url=${server.url}/refresh">` +
      `<script>document.querySelector("h1").textContent = "Run"</script>` +
      `<script src="${server.url}/script"></script>` +
      "<div>".repeat(2000),
  });
  await page.goto(appPage(`/tasks/${taskId}/files/deep.html`));
  const opening = page.waitForEvent("popup");
  await page.getByRole("link", { name: "Open it in your browser" }).click();
  const opened = await opening;
  await expect(opened.getByRole("heading", { name: "Not run" })).toHaveCSS("color", "rgb(1, 2, 3)");
  await expect(opened.getByAltText("Written in")).toHaveJSProperty("naturalWidth", 2);
  // Long enough for a load to start; there is nothing to wait for if none does.
  await opened.waitForTimeout(1000);
  await expect(opened.getByRole("heading", { name: "Not run" })).toBeVisible();
  await expect(opened.getByAltText("Beside it")).toHaveJSProperty("naturalWidth", 0);
  expect([new URL(opened.url()).pathname.startsWith("/v1/files/"), server.asked()]).toEqual([
    true,
    { asked: [], connections: 0 },
  ]);
  // It would have heard: the same server answers one that does ask.
  await page.request.get(`${server.url}/heard`);
  expect(server.asked().asked).toEqual(["/heard"]);
  server.close();
  await opened.close();
  await finish();
});

/** Small pages that would take the browser long to read, to draw or to write out again. */
const HEAVY: Readonly<Record<string, string>> = {
  "deep.html": "<div>".repeat(2000),
  "attributes.html": `<p ${Array.from({ length: 2000 }, (_, i) => `a${i}`).join(" ")}>`,
  "copies.html": `<a href="x">y</a><p><b class="${"x".repeat(50_000)}">${"<p>x".repeat(45_000)}`,
  "many.html": `<p>${Array.from({ length: 200 }, (_, i) => `<b id=${i}>`).join("")}${"<p>x".repeat(3000)}`,
  "elements.html": "<p>".repeat(100_001),
  "attributes-in-all.html":
    `<p ${Array.from({ length: 400 }, (_, i) => `a${i}`).join(" ")}>`.repeat(501),
};

/** Much style, of one element and in a rule. */
const STYLED: Readonly<Record<string, string>> = {
  "own.html": `<p style="${" overflow:".repeat(40_000)}">Hi</p>`,
  "rule.html": `<style>p { --x: ${" overflow:".repeat(20_000)} }</style>`,
};

test("has the answers of a page to press however much style it has", async ({ page }) => {
  const asks = `<h2 data-decision="Now?">Now?</h2><p data-option="Yes">Yes<p data-option="No">No`;
  const files = Object.entries(STYLED).map(([path, style]) => [path, `${asks}</p>${style}`]);
  const { taskId, finish } = await taskWith(page, Object.fromEntries(files));
  for (const path of Object.keys(STYLED)) {
    await page.goto(appPage(`/tasks/${taskId}/files/${path}`));
    await page.frameLocator("iframe").getByRole("link", { name: "Pick No" }).click();
    await showsPicked(page, "No", true);
  }
  await finish();
});

test("draws an HTML file whatever the fields of its form are called", async ({ page }) => {
  const { taskId, finish } = await taskWith(page, {
    "form.html": `<h1>The form</h1><form><input name="getAttributeNames"></form>`,
  });
  await page.goto(appPage(`/tasks/${taskId}/files/form.html`));
  await expect(page.frameLocator("iframe").locator("input")).toHaveCount(1);
  await finish();
});

test("shows an HTML file that would hold the app up as its text", async ({ page }) => {
  // The last is all words from there on, so the app couldn't tell whether the browser emptied it.
  const files = { ...HEAVY, "words.html": "<p>Hi</p><plaintext>there" };
  const { taskId, finish } = await taskWith(page, files);
  for (const [path, text] of Object.entries(files)) {
    await page.goto(appPage(`/tasks/${taskId}/files/${path}`));
    await expect(page.locator(".reader-text")).toHaveText(text);
    await expect(page.getByText("It can't be drawn here as a page")).toBeVisible();
    await expect(page.locator("iframe")).toHaveCount(0);
  }
  await finish();
});

const topOf = async (it: Locator) => (await it.boundingBox())?.y ?? -1;
async function bottomOf(it: Locator) {
  const box = await it.boundingBox();
  return box === null ? Infinity : box.y + box.height;
}

test("a soft keyboard covers neither the answer being written nor what sends it", async ({
  page,
}) => {
  await softKeyboard(page);
  await page.setViewportSize({ width: 390, height: 844 });
  const asks = ["First?", "Second?", "Third?", "Fourth?"]
    .map(
      (it) => `<h2 data-decision="${it}">${it}</h2><p data-option="Yes">Yes<p data-option="No">No`,
    )
    .join("");
  const { taskId, finish } = await taskWith(page, { "decide.html": `<h1>Decide</h1>${asks}` });
  await page.goto(appPage(`/tasks/${taskId}/files/decide.html`));
  await page.frameLocator("iframe").getByRole("link", { name: "Decision 3: answer it" }).click();
  const sheet = page.getByRole("region", { name: "Your answers" });
  await sheet.getByRole("button", { name: "Answer in your own words" }).click();
  const words = sheet.getByRole("textbox", { name: /: Third\?$/ });
  await expect(words).toBeFocused();
  await page.evaluate("bazhenKeyboard(336)");
  const send = sheet.getByRole("button", { name: /^Send/ });
  await expect.poll(() => bottomOf(send)).toBeLessThanOrEqual(844 - 336);
  await expect.poll(async () => (await topOf(send)) - (await bottomOf(words))).toBeGreaterThan(0);
  expect(await topOf(words)).toBeGreaterThan(await bottomOf(sheet.getByRole("status")));
  await page.keyboard.type("Not yet");
  await expect(words).toHaveValue("Not yet");

  await page.evaluate("bazhenKeyboard(0)");
  await expect.poll(() => bottomOf(send)).toBeGreaterThan(844 - 336);
  await expect(words).toHaveValue("Not yet");

  // All answered on a small phone, where what stays under the answers is at its highest.
  await page.setViewportSize({ width: 375, height: 667 });
  for (const number of [1, 2, 4]) {
    await sheet.getByRole("button", { name: "Close" }).click();
    await page
      .frameLocator("iframe")
      .getByRole("link", { name: "Pick Yes" })
      .nth(number - 1)
      .click();
  }
  await sheet.getByRole("button", { name: "Review and send" }).click();
  const count = sheet.getByRole("status");
  await expect(count).toHaveText("4 of 4 answered");
  await sheet.getByRole("button", { name: "Add a note" }).click();
  const note = sheet.getByRole("textbox", { name: /: Fourth\?$/ });
  await expect(note).toBeFocused();
  const bar = page.getByRole("tab", { name: "Notebook" });
  await expect(bar).toBeVisible();
  const before = await sheet.boundingBox();
  await page.evaluate("bazhenKeyboard(336)");
  await expect(bar).toBeHidden();
  await expect.poll(() => bottomOf(send)).toBeLessThanOrEqual(667 - 336);
  await expect.poll(async () => (await topOf(send)) - (await bottomOf(note))).toBeGreaterThan(0);
  expect(await topOf(count)).toBeGreaterThanOrEqual(0);
  expect(await topOf(note)).toBeGreaterThan(await bottomOf(count));
  const lines = await page.evaluate<number>(`(() => {
    const field = document.activeElement;
    return (field.clientHeight - 20) / parseFloat(getComputedStyle(field).lineHeight);
  })()`);
  expect(lines).toBeGreaterThanOrEqual(3);
  await page.evaluate("bazhenKeyboard(0)");
  await expect(bar).toBeVisible();
  await expect.poll(() => sheet.boundingBox()).toEqual(before);
  await finish();
});
