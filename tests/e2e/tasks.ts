import type { Page } from "@playwright/test";
import { workDir } from "./env.ts";
import { post } from "./page.ts";

/** Posts actions to the run's daemon, as another paired browser than `page`'s would. */
export const actOf = (page: Page) => async (path: string, body: object) =>
  Object(await post(page, path, body));

/** Starts a new agent on open task `taskId`, as a worker, renames it `name`, and answers its id. */
export async function startOn(page: Page, taskId: string, name: string): Promise<string> {
  const body = { harness: "claude-code", preset: "worker", cwd: workDir() };
  const agentId = String(
    Reflect.get(await post(page, `/v1/tasks/${taskId}/start`, body), "agentId"),
  );
  await post(page, `/v1/agents/${agentId}/rename`, { name });
  return agentId;
}
