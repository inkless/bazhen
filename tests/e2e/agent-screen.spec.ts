import { readFileSync } from "node:fs";
import type { Page } from "@playwright/test";
import { appPage, expect, screen, test } from "./page.ts";
import { type Probe, launchProbe } from "./probe.ts";

// The web app's page of an agent, end to end: the page, the daemon and a holder. The agent's
// program is the key probe, which logs exactly the bytes it receives.

/** A line that ends at a shell's prompt: xterm pads the rest of the row with blanks. */
const PROMPT = /[$#%>][\s\u00a0]*$/m;

const hex = (text: string) => Buffer.from(text, "latin1").toString("hex");

/** Opens the page of a new agent that runs the key probe, and focuses its terminal. */
async function agent(page: Page, ...options: string[]) {
  const program = await launchProbe(page, ...options);
  await page.goto(appPage(`/agents/${program.agentId}`));
  // With no terminal, what the page says instead, so that a failure shows why.
  const shown = async () => (await screen(page)) || (await page.locator("body").innerText());
  await expect.poll(shown, { timeout: 15_000 }).toContain("key-probe ready");
  await page.getByRole("textbox", { name: "Terminal input" }).focus();
  return program;
}

test("an agent's page shows its live terminal, and typing there drives it", async ({ page }) => {
  const program = await agent(page);
  const since = program.mark();
  await page.keyboard.press("Shift+Enter");
  await page.keyboard.type("x");
  await expect.poll(() => program.received(since)).toContain(hex("\x1b\rx"));
  await expect(page.locator(".terminal-size")).toHaveAttribute("data-driving", "true");
});

test("the wheel over an agent's alternate screen sends its program nothing", async ({ page }) => {
  const program = await agent(page, "--alternate-on-key");
  await page.keyboard.type("!");
  await expect.poll(() => screen(page)).toContain("on the alternate screen");
  await page.locator(".terminal-well .xterm-screen").hover();
  const since = program.mark();
  await page.mouse.wheel(0, -400);
  // Input is delivered in order: once this key arrives, anything the wheel sent has too.
  await page.keyboard.type("s");
  await expect.poll(() => program.received(since)).toContain(hex("s"));
  expect(program.received(since)).toBe(hex("s"));
});

/** Puts a picture of 40 by 30 in the page's clipboard. */
const copyPicture = (page: Page) =>
  page.evaluate(`(async () => {
    const canvas = new OffscreenCanvas(40, 30);
    canvas.getContext("2d").fillRect(0, 0, 40, 30);
    const picture = await canvas.convertToBlob({ type: "image/png" });
    await navigator.clipboard.write([new ClipboardItem({ "image/png": picture })]);
  })()`);

/** The path of an image at the end of what a program received, which may start with a focus report. */
const PASTED_PATH = /\/\S+\/images\/\S+\.png$/;

const received = (program: Probe, since: number) =>
  Buffer.from(program.received(since), "hex").toString("latin1");

/** Says whether the file whose path a program received is a whole PNG, and its size. */
const pictureFor = (program: Probe, since: number) => {
  const [path = "no path"] = PASTED_PATH.exec(received(program, since)) ?? [];
  const bytes = readFileSync(path);
  return [
    bytes.subarray(-8, -4).toString("latin1"),
    bytes.readUInt32BE(16),
    bytes.readUInt32BE(20),
  ];
};

test.describe("with a clipboard", () => {
  test.use({ permissions: ["clipboard-read", "clipboard-write"] });

  test("Ctrl+V gives an agent the path of a file with the picture in the page's clipboard", async ({
    page,
  }) => {
    const program = await agent(page);
    await copyPicture(page);
    const since = program.mark();
    await page.keyboard.press("Control+V");
    await expect.poll(() => received(program, since)).toMatch(PASTED_PATH);
    expect(pictureFor(program, since)).toEqual(["IEND", 40, 30]);
  });

  test("a picture still on its way reaches the agent it was pasted for, though the page shows another", async ({
    page,
  }) => {
    const other = await launchProbe(page);
    const program = await agent(page);
    const { promise: arrived, resolve: arrive } = Promise.withResolvers<void>();
    await page.route(/\/v1\/terminals\/[^/]+\/images\?/, async (route) => {
      await arrived;
      await route.continue();
    });
    await copyPicture(page);
    const [since, others] = [program.mark(), other.mark()];
    await page.keyboard.press("Control+V");
    await expect(page.getByText("Pasting the image…")).toBeVisible();
    await page.locator(`.agent-line[data-agent="${other.agentId}"] .agent-line-open`).click();
    await expect(page).toHaveURL(new RegExp(`/agents/${other.agentId}$`));
    await expect(page.getByText("Pasting the image…")).toHaveCount(0);
    arrive();
    await expect.poll(() => received(program, since)).toMatch(PASTED_PATH);
    expect(pictureFor(program, since)).toEqual(["IEND", 40, 30]);
    expect(received(other, others)).not.toContain("/images/");
  });
});

/** Presses + Shell here, and answers the new shell's id once its prompt is drawn. */
async function shellHere(page: Page): Promise<string> {
  const answered = page.waitForResponse(
    (res) => res.request().method() === "POST" && new URL(res.url()).pathname === "/v1/shells",
  );
  await page.getByRole("button", { name: "+ Shell here" }).click();
  const body: unknown = await (await answered).json();
  const id = String(Reflect.get(Object(body), "terminalId"));
  await expect.poll(() => screen(page, id), { timeout: 15_000 }).toMatch(PROMPT);
  return id;
}

test("a shell opened beside an agent takes typing, and keeps its screen while hidden", async ({
  page,
}) => {
  await agent(page);
  const dock = page.getByRole("complementary", { name: "Shells for this agent" });
  const id = await shellHere(page);
  await dock.getByRole("textbox", { name: "Terminal input" }).focus();
  await page.keyboard.type("echo $((40 + 2))-here");
  await page.keyboard.press("Enter");
  await expect.poll(() => screen(page, id)).toContain("42-here");
  await page.getByRole("button", { name: "Shells 1" }).click();
  await expect(dock).toHaveCount(0);
  await expect(page.locator(".docked-room-main").getByRole("textbox")).toBeFocused();
  await page.getByRole("button", { name: "Shells 1" }).click();
  await expect(dock.getByRole("textbox", { name: "Terminal input" })).toBeFocused();
  await expect.poll(() => screen(page, id), { timeout: 15_000 }).toContain("42-here");
});

test("the keyboard alone closes a busy shell beside an agent, once asked about it", async ({
  page,
}) => {
  await agent(page);
  const dock = page.getByRole("complementary", { name: "Shells for this agent" });
  await shellHere(page);
  await dock.getByRole("textbox", { name: "Terminal input" }).focus();
  await page.keyboard.type("sleep 300");
  await page.keyboard.press("Enter");
  const tab = dock.getByRole("tab");
  await expect(tab).toContainText("running", { timeout: 15_000 });
  await tab.focus();
  await page.keyboard.press("Tab");
  await expect(dock.getByRole("button", { name: /^Close / })).toBeFocused();
  await page.keyboard.press("Enter");
  const question = page.getByRole("alertdialog", { name: /^sleep is still running in / });
  await expect(question.getByRole("button", { name: "Keep" })).toBeFocused();
  await page.keyboard.press("Shift+Tab");
  await expect(question.getByRole("button", { name: "Close it" })).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(tab).toHaveCount(0, { timeout: 15_000 });
  await expect(page.locator(".docked-room-main").getByRole("textbox")).toBeFocused();
});

test("stepping between shells goes on typing in the next, and leaves an agent its own keys", async ({
  page,
}) => {
  const program = await agent(page);
  const since = program.mark();
  await page.keyboard.press("Control+j");
  await page.keyboard.press("Control+\\");
  await expect.poll(() => program.received(since)).toContain(hex("\n\x1c"));
  const first = await shellHere(page);
  await shellHere(page);
  const dock = page.getByRole("complementary", { name: "Shells for this agent" });
  await dock.getByRole("textbox", { name: "Terminal input" }).focus();
  await page.keyboard.press("Control+Shift+BracketLeft");
  await page.keyboard.type("echo $((40 + 3))-next");
  await page.keyboard.press("Enter");
  await expect.poll(() => screen(page, first), { timeout: 15_000 }).toContain("43-next");
  await page.keyboard.press("Control+Shift+KeyJ");
  await expect(dock).toHaveCount(0);
  const hidden = program.mark();
  await page.keyboard.type("x");
  await expect.poll(() => program.received(hidden)).toContain(hex("x"));
});
