import { writeFileSync } from "node:fs";
import { join } from "node:path";
import type { Page } from "@playwright/test";
import { startDaemon } from "./daemon-process.ts";
import {
  appOrigin,
  closableAgents,
  closeAgents,
  restartableDaemon,
  socketCall,
} from "./daemons.ts";
import { workDir } from "./env.ts";
import { type FakeModel, fakeModel } from "./fake-model.ts";
import { expect, test, uniqueName } from "./page.ts";
import { pair, thenStopped } from "./restartable.ts";

// What a person answers beside a page of the Notebook, sent to a real Claude Code: what its model is
// told, and who gets it once the agent that made the page has ended or is closed.

test.use({ viewport: { width: 1600, height: 900 } });
test.beforeEach(() => test.setTimeout(120_000));

const SOON = { timeout: 30_000 };

const PAGE = `<h1>Keep the cart</h1>
<h2 data-decision="When is it cleared?">When is it cleared?</h2>
<ul><li data-option="Once it is paid (recommended)">Once it is paid
<li data-option="After a day">After a day</ul>
<h2 data-decision="Who hears of it?">Who hears of it?</h2>
<p data-option="Nobody">Nobody<p data-option="Support">Support`;

const once = () => ({ idempotencyKey: crypto.randomUUID() });
const textOf = (it: unknown, name: string) => String(Reflect.get(Object(it), name));

interface Stage {
  readonly model: FakeModel;
  /** The agent on the page's task. */
  readonly maker: string;
  readonly call: (method: string, path: string, body?: object) => Promise<unknown>;
  /** Starts one on no task, and answers its name. */
  readonly startOther: () => Promise<string>;
  readonly closeAll: () => Promise<void>;
}

/** The page of a task open in the app, its agent a Claude Code on a model of the test's. */
async function besideThePage(page: Page, body: (stage: Stage) => Promise<void>) {
  const model = await fakeModel();
  const daemon = restartableDaemon();
  startDaemon({ ...daemon, anthropic: model.url });
  await thenStopped(daemon, async () => {
    await pair(page, daemon);
    const { home } = daemon;
    const call: Stage["call"] = (method, path, over) =>
      socketCall(home, method, path, over && { ...once(), ...over });
    const claude = { harness: "claude-code", cwd: workDir() };
    const task = { title: "Keep the cart", brief: "Wait for the answers." };
    const taskId = textOf(await call("POST", "/v1/tasks", task), "taskId");
    const start = { ...claude, preset: "worker" };
    const maker = textOf(await call("POST", `/v1/tasks/${taskId}/start`, start), "agentId");
    const folder = textOf(await call("GET", `/v1/tasks/${taskId}`), "folder");
    writeFileSync(join(folder, "decide.html"), PAGE);
    await page.goto(`${appOrigin(daemon)}/tasks/${taskId}/files/decide.html`);
    const startOther = async () => {
      const name = uniqueName("other");
      await call("POST", "/v1/agents", { ...claude, name });
      return name;
    };
    const closeAll = async () => closeAgents(home, await closableAgents(home));
    await body({ model, maker, call, startOther, closeAll });
    // Left to the teardown when the test fails.
    await closeAll();
  }).finally(model.stop);
}

const panel = (page: Page) => page.getByRole("complementary", { name: "Your answers" });
const sendButton = (page: Page) => panel(page).getByRole("button", { name: /^Send(?! to:)/ });
const receiver = (page: Page) => panel(page).getByRole("button", { name: /^Send to:/ });
/** The line of each decision that isn't at hand, which says what was answered. */
const lineOf = (page: Page, question: string) =>
  panel(page).getByRole("button", { name: question });
const sent = (page: Page) => panel(page).getByRole("button", { name: /· sent$/ });

/** Picks an answer in the page and one in the panel, the second with words of the person's own. */
async function answer(page: Page) {
  const beside = panel(page);
  const made = page.frameLocator("iframe");
  await made.getByRole("link", { name: "Pick After a day" }).click(SOON);
  await expect(beside.getByRole("radio", { name: /^After a day/ })).toBeChecked();
  await lineOf(page, "Who hears of it?").click();
  await beside.getByRole("radio", { name: /^Support/ }).check();
  // Nothing is open any more, so none is at hand.
  await lineOf(page, "Who hears of it?").click();
  await beside.getByRole("button", { name: "Add a note" }).click();
  await beside.getByRole("textbox").fill('By mail,\nnot "chat" & <b>once</b>');
  await expect(beside.getByRole("status")).toHaveText("2 of 2 answered");
}

/** What the agents' model was told that holds an answer. */
const answersTold = ({ told }: FakeModel) => told.filter((it) => it.includes("After a day"));

test("answers beside a page reach the agent on its task as they were given, and stay there as sent", async ({
  page,
}) => {
  await besideThePage(page, async ({ model }) => {
    await answer(page);
    await sendButton(page).click();
    await expect(sent(page)).toHaveCount(2, SOON);
    await expect.poll(() => answersTold(model).length, SOON).toBe(1);
    const [told] = answersTold(model);
    for (const part of ["When is it cleared?", "Support", '"chat" & <b>once</b>']) {
      expect(told).toContain(part);
    }
    await page.reload();
    await expect(sent(page)).toHaveCount(2, SOON);
    await expect(panel(page).getByRole("status")).toHaveText("All answered");
    expect(answersTold(model)).toHaveLength(1);
  });
});

test("answers beside a page stay once its agent is closed, and go to another only as the person chooses it", async ({
  page,
}) => {
  await besideThePage(page, async ({ model, startOther, closeAll }) => {
    await answer(page);
    await closeAll();
    await expect(panel(page)).toContainText("takes no messages any more", SOON);
    await expect(sendButton(page)).toBeDisabled();
    await page.reload();
    await expect(lineOf(page, "When is it cleared?")).toContainText("After a day", SOON);
    await expect(lineOf(page, "Who hears of it?")).toContainText("Support");
    const other = await startOther();
    await expect(receiver(page)).toBeVisible(SOON);
    await expect(sendButton(page)).toBeDisabled();
    expect(answersTold(model)).toHaveLength(0);
    await receiver(page).click();
    await page.getByRole("option", { name: other }).click();
    await sendButton(page).click();
    await expect(sent(page)).toHaveCount(2, SOON);
    await expect.poll(() => answersTold(model).length, SOON).toBe(1);
  });
});

test("answers beside a page are taken for its agent while that isn't running, as the page says", async ({
  page,
}) => {
  await besideThePage(page, async ({ model, maker, call }) => {
    await answer(page);
    await expect(sendButton(page)).toBeEnabled(SOON);
    await call("POST", `/v1/agents/${maker}/signal`, { generation: 0, signal: "SIGKILL" });
    await expect(panel(page)).toContainText("It gets them once it is started again.", SOON);
    await sendButton(page).click();
    await expect(sent(page)).toHaveCount(2, SOON);
    expect(answersTold(model)).toHaveLength(0);
  });
});
