import { homedir, tmpdir, userInfo } from "node:os";
import { type BaseWindow, Menu, app } from "electron";
import { APP_ID } from "./app-id.ts";
import { bazhenHere } from "./bazhen-here.ts";
import { type Picked, manners } from "./platform.ts";
import { socketPath } from "./socket.ts";
import { openWindow, raise } from "./window.ts";

/** The launcher entry's file name, which is how a Linux desktop finds the window's name and icon. */
const DESKTOP_NAME = `${APP_ID}.desktop`;

const { menu, hidesOnClose, spellcheck } = manners(process.platform);

/**
 * The menu is there before the window, and tells it here of what is picked. Linux has no menu, so the
 * desktop suite says it here in its place.
 */
const PICKED = "bazhen-picked";
const events: NodeJS.EventEmitter = app;

/** Has closing `window` hide it, until the app quits. */
function hideOnClose(window: BaseWindow): void {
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
  const { uid } = userInfo();
  const runtimeDir = process.env["XDG_RUNTIME_DIR"];
  const socket = socketPath({ platform: process.platform, runtimeDir, tmp: tmpdir(), uid });
  const bazhen = bazhenHere(homedir(), process.resourcesPath, app.getVersion());
  const { window, pick } = openWindow({ socket, uid, spellcheck, bazhen });
  if (hidesOnClose) hideOnClose(window);
  app.on("second-instance", () => raise(window));
  events.on(PICKED, pick);
  // On a Mac: a click on the Dock icon, and on a notification.
  app.on("activate", () => raise(window));
  app.on("did-become-active", () => raise(window));
}

app.setDesktopName(DESKTOP_NAME);
app.enableSandbox();
// A page's workers end with the page.
app.commandLine.appendSwitch("disable-blink-features", "SharedWorkerExtendedLifetime");
const does = (picked: Picked) => void events.emit(PICKED, picked);
Menu.setApplicationMenu(menu === null ? null : Menu.buildFromTemplate(menu(does)));

if (app.requestSingleInstanceLock()) void app.whenReady().then(start);
else app.quit();
