import { join } from "node:path";
import { fileURLToPath } from "node:url";
import type { Page } from "@playwright/test";
import { readKeyLog } from "../support/key-log.ts";
import { runAsNextAgent } from "../support/programs.ts";
import { workDir } from "./env.ts";
import { appPage, daemonHome, expect, screen, startAgent } from "./page.ts";

const work = workDir();
const probe = fileURLToPath(new URL("../support/key-probe.ts", import.meta.url));

export interface Probe {
  readonly agentId: string;
  /** How much the program has received so far: a point to read on from. */
  mark(): number;
  /** What the program received after `mark`, as hex. */
  received(mark?: number): string;
}

/** Opens the page of a new agent whose program is the key probe, run with `options`. */
export const launchProbe = (page: Page, ...options: string[]) =>
  launchProbeIn(page, work, ...options);

/** {@link launchProbe} in the folder `cwd`, in the project made of it, if one is. */
export async function launchProbeIn(page: Page, cwd: string, ...options: string[]): Promise<Probe> {
  const log = join(work, `keys-${Date.now().toString(36)}.log`);
  const agentId = await runAsNextAgent(
    daemonHome(),
    [process.execPath, probe, log, ...options],
    () => startAgent(page, undefined, cwd),
    (done, what) => expect.poll(done, { message: what, timeout: 20_000 }).toBe(true),
  );
  await page.goto(appPage(`/agents/${agentId}`));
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
  };
}
