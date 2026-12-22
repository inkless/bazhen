import type { Page } from "@playwright/test";
import { appPage, expect, screen, status, test } from "./page.ts";
import { launchProbe } from "./probe.ts";

// The new app's terminal against the real daemon. No screen of the app shows one yet, so its page
// opens the widget's session from the dev server's own modules, over the page's own WebSocket.

const hex = (text: string) => Buffer.from(text).toString("hex");

/** Opens a view of `terminalId` over the app's page, and answers when it shows `text`. */
async function openWidget(page: Page, terminalId: string, text: string): Promise<void> {
  await page.goto(appPage());
  await expect(page.getByRole("main")).toBeVisible();
  await page.evaluate(`(async () => {
    const { openSession } = await import("/src/terminal/session.ts");
    const { DEFAULT_KEY_MAP } = await import("/src/terminal/keymap.ts");
    const { protocolId } = await (await fetch("/v1/health")).json();
    const host = document.createElement("div");
    host.className = "terminal-host";
    host.style.cssText = "position: fixed; inset: 0; z-index: 9999";
    document.body.append(host);
    const nothing = () => {};
    const env = {
      socket(path, events) {
        const ws = new WebSocket(location.origin.replace(/^http/, "ws") + path);
        ws.binaryType = "arraybuffer";
        host.answered = () => new Promise((done) => {
          ws.addEventListener("message", ({ data }) => {
            if (typeof data === "string" && JSON.parse(data).type === "pong") done();
          });
          ws.send(JSON.stringify({ type: "ping" }));
        });
        ws.onopen = () => events.open();
        ws.onclose = (e) => events.close(e.code);
        ws.onmessage = ({ data }) =>
          events.message(typeof data === "string" ? data : new Uint8Array(data));
        host.asked = [];
        const send = (data) => {
          if (typeof data === "string") host.asked.push(JSON.parse(data).type);
          ws.send(data);
        };
        return { send, close: () => ws.close() };
      },
      setTimeout: (run, ms) => window.setTimeout(run, ms),
      clearTimeout: (timer) => window.clearTimeout(timer),
      visible: () => true,
      onVisibility: () => nothing,
      onOnline: () => nothing,
      cutOff: nothing,
      protocol: protocolId,
      log: (...said) => console.warn(...said),
    };
    const options = {
      terminalId: ${JSON.stringify(terminalId)},
      kind: "agent",
      theme: "dark",
      keyMap: DEFAULT_KEY_MAP,
      lateFont: null,
    };
    const events = {
      status: (now) => { host.dataset.driving = String(now.driving === true); },
      geometry: nothing,
      notice: nothing,
      follow: nothing,
    };
    openSession(host, env, options, events);
  })()`);
  await expect.poll(() => screen(page, terminalId)).toContain(text);
}

test("the first key typed in a view that was watching takes the terminal over and reaches the program", async ({
  page,
  context,
}) => {
  const program = await launchProbe(page);
  await page.getByRole("region", { name: "terminal" }).locator(".xterm-screen").click();
  await expect(status(page)).toHaveText("Driving");
  const terminalId = await page.evaluate<string>("Object.keys(globalThis.bazhenViews)[0]");

  const watching = await context.newPage();
  await openWidget(watching, terminalId, "key-probe ready");
  const widget = watching.locator("[data-driving]");
  await widget.locator(".xterm-screen").click();
  await expect(widget.locator(".xterm-helper-textarea")).toBeFocused();
  // The program asked for focus reports, so one that took the terminal over would have asked for
  // the lease by now, as would the click.
  const asked = await watching.evaluate("document.querySelector('[data-driving]').asked");
  expect(asked).toContain("hello");
  expect(asked).not.toContain("engage");
  // A round trip, so the driver below has had time to change. It proves no order: the daemon may
  // answer a ping ahead of a lease it has queued.
  await watching.evaluate("document.querySelector('[data-driving]').answered()");
  await expect(widget).toHaveAttribute("data-driving", "false");
  await expect(status(page)).toHaveText("Driving");

  const since = program.mark();
  await watching.keyboard.press("x");
  await expect(widget).toHaveAttribute("data-driving", "true");
  await expect.poll(() => program.received(since)).toContain(hex("x"));
  await watching.keyboard.press("y");
  await expect.poll(() => program.received(since)).toMatch(new RegExp(`${hex("x")}.*${hex("y")}$`));
  expect(program.received(since).split(hex("x"))).toHaveLength(2);
});
