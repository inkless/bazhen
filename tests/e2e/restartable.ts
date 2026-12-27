import type { Page } from "@playwright/test";
import { stopDaemon } from "./daemon-process.ts";
import { appOrigin, type RestartableDaemon } from "./daemons.ts";
import { giveKey, type PairedKey, pairKey } from "./pairing.ts";

/** Makes `page`'s browser one paired with `daemon` at its app's address, and answers its key. */
export async function pair(page: Page, daemon: RestartableDaemon): Promise<PairedKey> {
  const key = await pairKey(daemon.home, appOrigin(daemon), "e2e restartable");
  await giveKey(page.context(), key);
  return key;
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
