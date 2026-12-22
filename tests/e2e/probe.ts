import { join } from "node:path";
import { fileURLToPath } from "node:url";
import type { Page } from "@playwright/test";
import { readKeyLog } from "../support/key-log.ts";
import { runAsNextAgent } from "../support/programs.ts";
import { workDir } from "./env.ts";
import { daemonHome, expect, screen } from "./page.ts";

const work = workDir();
const probe = fileURLToPath(new URL("../support/key-probe.ts", import.meta.url));

/** The id of the agent launched last, from the daemon's state. */
function newestAgentId(state: unknown): string {
  const agents: unknown = Reflect.get(Object(state), "agents");
  const id: unknown = Array.isArray(agents) ? Reflect.get(Object(agents.at(-1)), "id") : undefined;
  if (typeof id !== "string") throw new Error("the daemon's state lists no agent");
  return id;
}

export interface Probe {
  readonly agentId: string;
  /** How much the program has received so far: a point to read on from. */
  mark(): number;
  /** What the program received after `mark`, as hex. */
  received(mark?: number): string;
  /** Binary frames the page sent: what the browser typed, or answered. */
  readonly sent: Buffer[];
  /** Each stream the page opened, when it opened and when it closed. */
  readonly sockets: readonly { opened: number; closed?: number }[];
}

/** Launches an agent from the page whose program is the key probe, run with `options`. */
export const launchProbe = (page: Page, ...options: string[]) =>
  launchProbeIn(page, work, ...options);

/** {@link launchProbe} in the folder `cwd`, whose name is the agent's project. */
export async function launchProbeIn(page: Page, cwd: string, ...options: string[]): Promise<Probe> {
  const sent: Buffer[] = [];
  const sockets: { opened: number; closed?: number }[] = [];
  page.on("websocket", (ws) => {
    // The dev server's hot-reload socket is not a terminal's.
    if (!ws.url().includes("/v1/terminals/")) return;
    const socket: { opened: number; closed?: number } = { opened: Date.now() };
    sockets.push(socket);
    ws.on("close", () => (socket.closed = Date.now()));
    ws.on("framesent", ({ payload }) => {
      if (typeof payload !== "string") sent.push(payload);
    });
  });
  const log = join(work, `keys-${Date.now().toString(36)}.log`);
  const agentId = await runAsNextAgent(
    daemonHome(),
    [process.execPath, probe, log, ...options],
    async () => {
      await page.goto("/");
      await page.getByPlaceholder("/path/to/project").fill(cwd);
      await page.getByRole("button", { name: "Launch Claude Code" }).click();
      await expect(page.getByRole("region", { name: "terminal" })).toBeVisible();
      return newestAgentId(await (await page.request.get("/v1/state")).json());
    },
    (done, what) => expect.poll(done, { message: what, timeout: 20_000 }).toBe(true),
  );
  await expect.poll(() => screen(page), { timeout: 10_000 }).toContain("key-probe ready");
  // What had arrived, not a time: a chunk logged in the same millisecond as a time would count.
  const all = () =>
    readKeyLog(log)
      .map((a) => a.hex)
      .join("");
  return {
    agentId,
    mark: () => all().length,
    received: (mark = 0) => all().slice(mark),
    sent,
    sockets,
  };
}
