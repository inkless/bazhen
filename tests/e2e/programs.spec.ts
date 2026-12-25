import { chmodSync, writeFileSync } from "node:fs";
import { startDaemon } from "./daemon-process.ts";
import {
  appOrigin,
  closableAgents,
  closeAgents,
  restartableDaemon,
  sessionOf,
  socketCall,
} from "./daemons.ts";
import { postHook } from "../support/hooks.ts";
import { workDir } from "./env.ts";
import { dropRaised, raiseApproval } from "./needs.ts";
import { expect, screen, test } from "./page.ts";
import { dismissNotices } from "./pairing.ts";
import { pair, thenStopped } from "./restartable.ts";

// A phone, and with no cookie: the run's own pairing would be sent to this daemon too.
test.use({
  storageState: { cookies: [], origins: [] },
  hasTouch: true,
  isMobile: true,
  viewport: { width: 390, height: 844 },
});

/** A script longer than a phone's screen, that says `word`. */
const script = (word: string) =>
  `#!/bin/sh\n${"# a line to read\n".repeat(80)}echo "it said ${word}"\n`;

test("a program runs only as the person confirmed it: an edit waits to be read, and Stop ends it", async ({
  page,
}, testInfo) => {
  test.setTimeout(120_000);
  const file = testInfo.outputPath("notify");
  writeFileSync(file, script("one"));
  chmodSync(file, 0o700);
  const daemon = restartableDaemon();
  startDaemon({ ...daemon, config: `[programs.notify]\nfile = "${file}"\n` });
  await thenStopped(daemon, async () => {
    await pair(page, daemon);
    await page.goto(`${appOrigin(daemon)}/settings`);
    const programs = page.getByRole("region", { name: "Programs" });
    const sheet = page.getByRole("dialog", { name: "notify" });
    const confirm = sheet.getByRole("button", { name: "Confirm" });
    const tried = programs.getByRole("group", { name: "Output" });

    await expect(programs).toContainText("Waiting for you.");
    await expect(programs.getByRole("button", { name: "Try, notify" })).toHaveCount(0);
    await programs.getByRole("button", { name: "Read and confirm, notify" }).tap();
    await expect(sheet).toContainText("Read to the end to confirm it.");
    await expect(confirm).toBeDisabled();
    await sheet.locator(".sheet-body").evaluate((body) => body.scrollTo(0, body.scrollHeight));
    await confirm.tap();
    await expect(sheet).toHaveCount(0);

    await programs.getByRole("button", { name: "Try, notify" }).tap();
    await expect(tried).toHaveText("it said one");

    writeFileSync(file, script("two"));
    await page.reload();
    await expect(programs).toContainText("Its text changed since you confirmed it.", {
      timeout: 40_000,
    });
    await programs.getByRole("button", { name: "Try, notify" }).tap();
    await expect(tried).toHaveText("it said one");

    await programs.getByRole("button", { name: "Read the change, notify" }).tap();
    await expect(sheet).toContainText('echo "it said two"');
    await sheet.locator(".sheet-body").evaluate((body) => body.scrollTo(0, body.scrollHeight));
    await confirm.tap();
    await expect(sheet).toHaveCount(0);
    await programs.getByRole("button", { name: "Try, notify" }).tap();
    await expect(tried).toHaveText("it said two");

    await programs.getByRole("button", { name: "Stop, notify" }).tap();
    await expect(programs).toContainText("Stopped.");
    await expect(programs.getByRole("button", { name: "Try, notify" })).toHaveCount(0);
    // Another spec counts what this daemon's inbox holds.
    await dismissNotices(daemon.home);
  });
});

test("a script confirmed as the approver answers requests from the press of On until the press of Off", async ({
  page,
}, testInfo) => {
  test.setTimeout(120_000);
  const file = testInfo.outputPath("approver");
  writeFileSync(file, "#!/bin/sh\necho yes\necho the test says so\n");
  chmodSync(file, 0o700);
  const daemon = restartableDaemon();
  const { home } = daemon;
  startDaemon({ ...daemon, config: `[programs.approver]\nfile = "${file}"\n` });
  await thenStopped(daemon, async () => {
    await pair(page, daemon);
    const origin = appOrigin(daemon);
    const toggle = page.getByRole("radiogroup", { name: "Approver" });
    const open = page.getByRole("list", { name: "Open" });
    await page.goto(`${origin}/settings`);
    await expect(page.getByRole("button", { name: "Read and confirm, approver" })).toBeVisible();
    await expect(toggle).toHaveCount(0);

    const program = `${origin}/v1/programs/approver`;
    const offer: unknown = await (await page.request.get(`${program}/offer`)).json();
    const confirmed = await page.request.post(`${program}/confirm`, {
      headers: { origin },
      data: { idempotencyKey: crypto.randomUUID(), digest: Reflect.get(Object(offer), "digest") },
    });
    expect(confirmed.ok(), await confirmed.text()).toBe(true);
    await expect(toggle.getByRole("radio", { name: "Off" })).toBeChecked();
    await toggle.getByText("On", { exact: true }).tap();
    await expect(toggle.getByRole("radio", { name: "On" })).toBeChecked();

    const started = await socketCall(home, "POST", "/v1/agents", {
      idempotencyKey: crypto.randomUUID(),
      harness: "claude-code",
      cwd: workDir(),
    });
    const agentId = String(Reflect.get(Object(started), "agentId"));
    await page.goto(`${origin}/agents/${agentId}`);
    await expect.poll(() => screen(page), { timeout: 20_000 }).toContain("Claude Code");
    const { stdout } = await postHook(home, agentId, "PermissionRequest", {
      session_id: await sessionOf(home, agentId),
      hook_event_name: "PermissionRequest",
      tool_name: "Bash",
      tool_input: { command: "ship answered-by-script" },
    });
    expect(stdout).toContain('"behavior":"allow"');

    await page.goto(`${origin}/settings`);
    await toggle.getByText("Off", { exact: true }).tap();
    await expect(toggle.getByRole("radio", { name: "Off" })).toBeChecked();
    await page.goto(`${origin}/needs-you`);
    await raiseApproval(home, agentId, "ship asked-of-the-person");
    await expect(open).toContainText("ship asked-of-the-person");
    await expect(open).not.toContainText("answered-by-script");

    dropRaised();
    await closeAgents(home, await closableAgents(home));
    await dismissNotices(home);
  });
});
