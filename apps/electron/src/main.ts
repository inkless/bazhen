import { join } from "node:path";
import { type BrowserWindow, Menu, app } from "electron";
import { manners } from "./platform.ts";
import { openWindow, raise } from "./window.ts";

/** The launcher entry's file name, which is how a Linux desktop finds the window's name and icon. */
const DESKTOP_NAME = "io.github.bazhen.app.desktop";

const { menu, hidesOnClose, spellcheck } = manners(process.platform);

/** Has closing `window` hide it, until the app quits. */
function hideOnClose(window: BrowserWindow): void {
  let quits = false;
  app.on("before-quit", () => {
    quits = true;
  });
  window.on("close", (event) => {
    if (quits) return;
    event.preventDefault();
    if (!window.isFullScreen()) {
      window.hide();
      return;
    }
    // Hidden while full screen, a Mac window leaves its empty space behind.
    window.once("leave-full-screen", () => window.hide());
    window.setFullScreen(false);
  });
}

function start(): void {
  const window = openWindow(join(app.getPath("userData"), "address.json"), spellcheck);
  if (hidesOnClose) hideOnClose(window);
  app.on("second-instance", () => raise(window));
  // On a Mac: a click on the Dock icon, and on a notification.
  app.on("activate", () => raise(window));
  app.on("did-become-active", () => raise(window));
}

app.setDesktopName(DESKTOP_NAME);
app.enableSandbox();
Menu.setApplicationMenu(menu === null ? null : Menu.buildFromTemplate([...menu]));

if (app.requestSingleInstanceLock()) void app.whenReady().then(start);
else app.quit();
