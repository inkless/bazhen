import { test as playwrightTest, expect } from "@playwright/test";

/**
 * Playwright's test, its page's routes stopped before the test's context closes. The page goes on
 * reading as a test ends, and a route still awaiting `route.fetch` then fails with the context's
 * close, charged to whichever test the worker is running by then. A route that fails while the
 * test runs still fails it. It needs no daemon, so the gallery takes it as it is; every other spec
 * takes page.ts's, which adds its daemon's agents.
 */
export const test = playwrightTest.extend({
  page: async ({ page }, use) => {
    await use(page);
    // Playwright refuses to unroute a page that is closed, and a test may close its own.
    if (!page.isClosed()) await page.unrouteAll({ behavior: "ignoreErrors" });
  },
});

export { expect };
