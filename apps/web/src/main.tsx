import { followFocusRing } from "@bazhen/web-ui/focus-ring.ts";
import { startPageFaces } from "@bazhen/web-ui/font.ts";
import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import pageProtocol from "virtual:bazhen/protocol-id";
import { createApp } from "./app.tsx";
import { type ClientEnv, createClient } from "./client/client.ts";
import { browserKeys } from "./client/key.ts";
import { type Bare, type Shown, showingPass } from "./client/pass.ts";
import { type Company, company } from "./client/reach.ts";
import { browserHost } from "./host/host.ts";
import { MeansContext } from "./screens/task-files/charts/charts.ts";
import { meansOf } from "./screens/task-files/charts/frame.ts";
import { followFinds } from "./shell/find-in-page.ts";
import { followOpenFiles } from "./shell/open-files.ts";
import { followSteps } from "./shell/router.tsx";
import { followPresses } from "./shell/terminal-focus.ts";
import { followVisits } from "./shell/visits.ts";
import { linkManifest, thisPlatform } from "./terminal/install.ts";

/** What the desktop app has a page hear while it shows another computer's (apps/electron, sight.ts). */
const ATTENDED_EVENT = "bazhen-attended";

/** The client's world in this page: its daemon is the origin that served it. */
const browserEnv = (): Omit<ClientEnv, keyof Shown | keyof Company> &
  Omit<Bare, keyof Company> => ({
  origin: location.origin,
  fetch: (path, init) => window.fetch(path, init),
  socket(path, events, protocols) {
    const url = `${location.origin.replace(/^http/, "ws")}${path}`;
    const socket = new WebSocket(url, protocols);
    socket.binaryType = "arraybuffer";
    socket.addEventListener("open", () => events.open());
    socket.addEventListener("message", (e: MessageEvent<unknown>) => {
      if (typeof e.data === "string") events.message(e.data);
      else if (e.data instanceof ArrayBuffer) events.message(new Uint8Array(e.data));
    });
    socket.addEventListener("close", (e) => events.close(e.code));
    return { send: (data) => socket.send(data), close: () => socket.close() };
  },
  now: () => Date.now(),
  random: () => Math.random(),
  setTimeout: (run, ms) => window.setTimeout(run, ms),
  clearTimeout: (timer) => window.clearTimeout(timer),
  visible: () => document.visibilityState === "visible",
  onVisibility(listener) {
    document.addEventListener("visibilitychange", listener);
    return () => document.removeEventListener("visibilitychange", listener);
  },
  onOnline(listener) {
    window.addEventListener("online", listener);
    return () => window.removeEventListener("online", listener);
  },
  onAttended(listener) {
    const hear = (event: Event) => listener(event instanceof CustomEvent && event.detail === true);
    window.addEventListener(ATTENDED_EVENT, hear);
    return () => window.removeEventListener(ATTENDED_EVENT, hear);
  },
  newKey: () => crypto.randomUUID(),
  protocol: pageProtocol,
  build: document.querySelector<HTMLMetaElement>('meta[name="bazhen-build"]')?.content ?? null,
  log: (message, detail) => console.warn(message, detail),
});

followFocusRing({ window, root: document.documentElement });
startPageFaces();
followPresses();
followVisits();
followOpenFiles();
followSteps();
followFinds();

const bare = { ...browserEnv(), ...company() };
const env = { ...bare, ...showingPass(bare, browserKeys()) };
const client = createClient(env);
const host = browserHost(window);
linkManifest(document, thisPlatform(host.platform));
const app = createApp(client, host, {
  ...env,
  cutOff: () => client.askHealth(),
});
const charts = meansOf(() => import("virtual:bazhen/chart-drawer"));
client.start();
window.addEventListener("pagehide", () => app.dispose());

const root = document.getElementById("root");
if (!root) throw new Error("missing #root element");
createRoot(root).render(
  <StrictMode>
    <MeansContext value={charts}>
      <app.Page />
    </MeansContext>
  </StrictMode>,
);
