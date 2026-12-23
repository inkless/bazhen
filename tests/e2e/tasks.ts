import type { Page } from "@playwright/test";
import { expect } from "./page.ts";

/**
 * Posts an action to the daemon `page` is on, as another page would, and answers its body. It sends
 * the page's Origin, as a browser does: a paired browser's action without one is refused. Taken
 * from the page's address as it stands, so call it once the page is on the daemon's own.
 */
export function actOf(page: Page) {
  const { origin } = new URL(page.url());
  return async (path: string, body: object) => {
    const data = { idempotencyKey: crypto.randomUUID(), ...body };
    const res = await page.request.post(`${origin}${path}`, { headers: { origin }, data });
    expect(res.ok()).toBe(true);
    return Object(await res.json());
  };
}
