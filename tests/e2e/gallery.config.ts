import { fileURLToPath } from "node:url";
import { defineConfig, devices } from "@playwright/test";
import { refuseOutsideRenderer } from "./renderer.ts";

// The renderer is the browser stage of tests/real/Dockerfile, which test-real's image and CI's
// gallery job are both built from. Its stories draw with no daemon, so none is started.
refuseOutsideRenderer();

const port = 7951;

export default defineConfig({
  testDir: ".",
  testMatch: "gallery.spec.ts",
  // Each test is a group of its own, so CI's legs can deal the one spec out between them by
  // --shard; each leg runs one worker, one browser in the run's memory cap.
  fullyParallel: true,
  workers: 1,
  // A story's one test loads it, takes its picture and runs axe, which on a loaded runner nears
  // Playwright's default of 30 s.
  timeout: 60_000,
  reporter: [["list"], ["html", { open: "never" }], ["./support/shard-reporter.ts"]],
  // One renderer draws every baseline, so a name needs no platform or project, and a pixel that
  // differs is a change. A missing baseline fails: only --update writes them.
  snapshotPathTemplate: "{snapshotDir}/{testFileDir}/{testFileName}-snapshots/{arg}{ext}",
  updateSnapshots: "none",
  // threshold is pixelmatch's per-pixel colour tolerance, 0.2 by default: at 0 any change of
  // colour is a differing pixel.
  expect: { toHaveScreenshot: { maxDiffPixels: 0, threshold: 0 } },
  projects: [{ name: "chromium", use: { ...devices["Desktop Chrome"] } }],
  use: {
    baseURL: `http://127.0.0.1:${port}`,
    trace: "retain-on-failure",
    // Nothing a story draws may depend on the clock, the place or the device.
    reducedMotion: "reduce",
    timezoneId: "UTC",
    locale: "en-US",
    deviceScaleFactor: 1,
  },
  webServer: {
    command: "make web-app-dev",
    cwd: fileURLToPath(new URL("../..", import.meta.url)),
    env: { BAZHEN_WEB_PORT: String(port) },
    port,
    reuseExistingServer: false,
  },
});
