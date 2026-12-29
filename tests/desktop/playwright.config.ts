import { fileURLToPath } from "node:url";
import { defineConfig } from "@playwright/test";
import { type DesktopOptions, requireDisposableHost } from "./desktop.ts";

requireDisposableHost();

const swayConfig = fileURLToPath(new URL("sway.conf", import.meta.url));

export default defineConfig<DesktopOptions>({
  testDir: ".",
  testMatch: "*.spec.ts",
  workers: 1,
  timeout: 60_000,
  reporter: [["list"], ["html", { open: "never" }]],
  // The two ways a Linux desktop shows a window; the app picks by the session it is started in.
  projects: [
    { name: "x11", use: { session: "x11" } },
    // Its desktop has no keyboard, so no window there ever has the keys. What runs a real Bazhen is
    // the same on both, and takes its time.
    { name: "wayland", use: { session: "wayland" }, grepInvert: /@keyboard|@real/ },
  ],
  webServer: [
    {
      command: "Xvfb -displayfd 1 -screen 0 1600x1000x24 -nolisten tcp",
      wait: { stdout: /^(?<BAZHEN_TEST_X11>\d+)$/m },
      gracefulShutdown: { signal: "SIGTERM", timeout: 5_000 },
    },
    {
      command: `sway --config ${swayConfig}`,
      env: {
        WLR_BACKENDS: "headless",
        WLR_LIBINPUT_NO_DEVICES: "1",
        WLR_RENDERER: "pixman",
      },
      wait: { stdout: /^wayland (?<BAZHEN_TEST_WAYLAND>\S+)$/m },
      gracefulShutdown: { signal: "SIGTERM", timeout: 5_000 },
    },
  ],
});
