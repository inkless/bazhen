import { existsSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { defineConfig, devices } from "@playwright/test";

// The renderer is the browser stage of tests/real/Dockerfile, which test-real's image and CI's
// gallery job are both built from. Its stories draw with no daemon, so none is started.
const RENDERER = "/etc/bazhen-gallery-renderer";
if (!existsSync(RENDERER)) {
  throw new Error(
    `${RENDERER} is missing: the gallery runs only in the renderer that drew its baselines. ` +
      "Run make test-real ARGS=gallery, or make gallery-baselines to update them.",
  );
}

const port = 7951;

export default defineConfig({
  testDir: ".",
  testMatch: "gallery.spec.ts",
  reporter: [["list"], ["html", { open: "never" }]],
  projects: [{ name: "chromium", use: { ...devices["Desktop Chrome"] } }],
  use: { baseURL: `http://127.0.0.1:${port}`, trace: "retain-on-failure" },
  webServer: {
    command: "make web-dev",
    cwd: fileURLToPath(new URL("../..", import.meta.url)),
    env: { BAZHEN_WEB_PORT: String(port) },
    port,
    reuseExistingServer: false,
  },
});
