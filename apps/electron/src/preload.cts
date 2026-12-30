/**
 * What this computer's page gets of the app, and no other view does: `window.bazhenDesktop`. Each
 * thing the page may ask has a name of its own here, and main checks each again (`bridge.ts`).
 * Sandboxed, so a CommonJS file that may load Electron's own module alone.
 */
import type { DesktopBridge } from "./desktop-bridge.ts" with { "resolution-mode": "import" };
import type { ContextBridge, IpcRenderer } from "electron" with { "resolution-mode": "import" };

declare const require: (of: "electron") => {
  contextBridge: ContextBridge;
  ipcRenderer: IpcRenderer;
};
declare const location: { readonly protocol: string };

const { contextBridge, ipcRenderer } = require("electron");

const bridge: DesktopBridge = {
  version: 2,
  appVersion: () => ipcRenderer.invoke("app-version"),
  listen(hears) {
    ipcRenderer.on("computers", (_event, now) => hears.computers(now));
    ipcRenderer.on("open", (_event, what) => hears.open(what));
    void ipcRenderer.invoke("listen");
  },
  add: (destination, name) => ipcRenderer.invoke("add", destination, name),
  edit: (id, name, destination) => ipcRenderer.invoke("edit", id, name, destination),
  giveUp: () => ipcRenderer.invoke("give-up"),
  move: (id, to) => ipcRenderer.invoke("move", id, to),
  remove: (id) => ipcRenderer.invoke("remove", id),
};

// The app's own notices are shown in this view too, and get nothing.
if (location.protocol === "http:") contextBridge.exposeInMainWorld("bazhenDesktop", bridge);
