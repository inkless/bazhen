import { expect, type Page } from "@playwright/test";
import { stopDaemon } from "./daemon-process.ts";
import { appOrigin, type RestartableDaemon } from "./daemons.ts";
import { dismissNotices, issueCode } from "./pairing.ts";

/**
 * Pairs `page`'s browser with `daemon` through its app's origin, as global setup pairs the run's,
 * and dismisses the notice the pairing raised, so Needs you shows nothing.
 */
export async function pair(page: Page, daemon: RestartableDaemon): Promise<void> {
  const origin = appOrigin(daemon);
  const res = await page.context().request.post(`${origin}/v1/pairing`, {
    headers: { origin },
    data: { code: await issueCode(daemon.home), name: "e2e restartable" },
  });
  expect(res.ok(), await res.text()).toBe(true);
  const paired: unknown = await res.json();
  await dismissNotices(daemon.home, String(Reflect.get(Object(paired), "deviceId")));
}

const said = (error: unknown) => (error instanceof Error ? error.message : String(error));

/**
 * Runs `body`, then stops `daemon` whatever it did. When both fail, both are thrown, so a stop that
 * fails can't hide what failed the test.
 */
export async function thenStopped(
  daemon: RestartableDaemon,
  body: () => Promise<void>,
): Promise<void> {
  try {
    await body();
  } catch (error) {
    try {
      stopDaemon(daemon);
    } catch (stopping) {
      throw new AggregateError(
        [error, stopping],
        `${said(error)}\nand then its daemon didn't stop: ${said(stopping)}`,
        { cause: stopping },
      );
    }
    throw error;
  }
  stopDaemon(daemon);
}
