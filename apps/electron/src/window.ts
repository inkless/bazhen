import { join } from "node:path";
import { BaseWindow, app, nativeTheme } from "electron";
import { groundIn } from "./ground.ts";
import { openPage } from "./page.ts";
import { countIn } from "./title.ts";

/** Brings `window` up from wherever it is: hidden, minimised or behind others. */
export function raise(window: BaseWindow): void {
  if (window.isMinimized()) window.restore();
  window.show();
  window.focus();
}

/** What the system is in now. */
const scheme = () => (nativeTheme.shouldUseDarkColors ? "dark" : "light");

/** Opens the window onto the page of the daemon on `socket`, the person's own, whose id is `uid`. */
export function openWindow(socket: string, uid: number, spellcheck: boolean): BaseWindow {
  const ground = groundIn(join(app.getPath("userData"), "ground.json"));

  const window = new BaseWindow({
    title: "Bazhen",
    // What Electron keeps the window's state under, in the app's data folder.
    name: "bazhen",
    windowStatePersistence: true,
    width: 1280,
    height: 800,
    minWidth: 480,
    minHeight: 400,
    backgroundColor: ground.opening(scheme()),
  });
  const paint = (colour: string) => {
    window.setBackgroundColor(colour);
    view.setBackgroundColor(colour);
  };
  const view = openPage(
    { socket, uid, spellcheck },
    {
      titled(title) {
        window.setTitle(title);
        app.setBadgeCount(countIn(title));
      },
      coloured: (colour) => paint(ground.said(colour, scheme())),
      notified() {
        if (!window.isFocused()) raise(window);
      },
    },
  );
  view.setBackgroundColor(ground.opening(scheme()));

  const { contentView } = window;
  const fit = () => view.setBounds({ ...contentView.getBounds(), x: 0, y: 0 });
  contentView.addChildView(view);
  contentView.on("bounds-changed", fit);
  fit();
  // Electron leaves the page of a view running when its window goes.
  window.on("closed", () => view.webContents.close());
  return window;
}
