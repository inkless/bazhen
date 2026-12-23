// @vitest-environment happy-dom
import { act, createElement, use } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createApp } from "./app.tsx";
import { useHost } from "./host/hooks.ts";
import { fakeHost } from "./host/host.fixture.ts";
import { type Host, browserHost } from "./host/host.ts";
import { DeviceContext } from "./shell/device-settings.ts";
import { navigate } from "./shell/router.tsx";
import { useStores } from "./store/hooks.ts";
import { fakeStores } from "./store/stores.fixture.ts";
import { useNeedsYou } from "./subjects/needs-you.ts";
import { APPLE_KEY_MAP, DEFAULT_KEY_MAP } from "./terminal/keymap.ts";
import { SettingsContext } from "./terminal/streams.ts";
import { fakeStreams } from "./terminal/terminal.fixture.ts";

const STREAMS = fakeStreams({ screen: "" });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
});

/** A screen that reads a subject and the host, telling `seen` which host it was handed. */
function Screen({ seen }: { seen: unknown[] }) {
  useNeedsYou();
  seen.push(useHost());
  return null;
}

/** An app over a fake client of its own and `host`, rendering `Screen`. */
function start(host: Host = browserHost()) {
  const fake = fakeStores();
  const app = createApp(fake.stores.client, host, STREAMS);
  const seen: unknown[] = [];
  const root = createRoot(document.createElement("div"));
  roots.push(root);
  act(() => root.render(createElement(app.Root, null, createElement(Screen, { seen }))));
  return { fake, host, app, seen };
}

describe("createApp", () => {
  it("hands each app's screens its own stores and its own host", () => {
    const apps = [start(), start()];
    expect(
      apps.map(({ fake, host, seen }) => [
        fake.sent.map((sent) => sent.type),
        seen.every((handed) => handed === host),
      ]),
    ).toEqual([
      [["open"], true],
      [["open"], true],
    ]);
  });

  it("clears its badge when disposed", () => {
    const badges: number[] = [];
    const { app } = start({
      ...browserHost(),
      badge: (count) => {
        badges.push(count);
      },
    });
    app.dispose();
    expect(badges).toEqual([0]);
  });

  it("hands its screens the settings this device stored", () => {
    const { host, stored } = fakeHost();
    stored.set("bazhen.fontFamily", "Iosevka").set("bazhen.terminalTheme", "light");
    const app = createApp(fakeStores().client, host, STREAMS);
    const seen: unknown[] = [];
    const Reader = () => {
      seen.push([use(SettingsContext).fontFamily, useStores().startTheme]);
      return null;
    };
    const root = createRoot(document.createElement("div"));
    roots.push(root);
    act(() => root.render(createElement(app.Root, null, createElement(Reader))));
    expect(seen).toEqual([['"Iosevka"', "light"]]);
  });

  it.each([
    ["Macintosh; Intel Mac OS X 10_15_7", APPLE_KEY_MAP],
    ["X11; Linux x86_64", DEFAULT_KEY_MAP],
  ])("gives its terminals the keys of the platform it runs on: %s", (platform, keys) => {
    const agent = vi
      .spyOn(navigator, "userAgent", "get")
      .mockReturnValue(`Mozilla/5.0 (${platform})`);
    const app = createApp(fakeStores().client, fakeHost().host, STREAMS);
    agent.mockRestore();
    const seen: unknown[] = [];
    const Reader = () => {
      seen.push(use(SettingsContext).keyMap);
      return null;
    };
    const root = createRoot(document.createElement("div"));
    roots.push(root);
    act(() => root.render(createElement(app.Root, null, createElement(Reader))));
    expect(seen).toEqual([keys]);
  });

  it("closes every view its screens opened when disposed", () => {
    const { fake, app } = start();
    app.dispose();
    expect(fake.sent.map((sent) => sent.type)).toEqual(["open", "close"]);
  });
});

/** The app's whole page at `path`, over a fake client and host, drawn into the document. */
function openPage(path: string, stored: Record<string, string> = {}) {
  window.history.replaceState(null, "", path);
  const fake = fakeStores();
  const host = fakeHost();
  for (const [key, value] of Object.entries(stored)) host.host.storage.write(key, value);
  const app = createApp(fake.stores.client, host.host, STREAMS);
  const container = document.body.appendChild(document.createElement("div"));
  const root = createRoot(container);
  roots.push(root);
  act(() => root.render(createElement(app.Page)));
  const centre = () => container.querySelector("main h1")?.textContent ?? "";
  const heading = () => container.querySelector("h1")?.textContent;
  const rail = () => container.querySelector(".bz-shell") !== null;
  return { root, badges: host.badges, centre, heading, rail, fake, sent: fake.sent };
}

/** The args of each open of `view`. */
const opensOf = (sent: ReturnType<typeof fakeStores>["sent"], view: string) =>
  sent.flatMap((s) => (s.type === "open" && s.view === view ? [s.args] : []));

describe("the page", () => {
  beforeEach(() => document.body.replaceChildren());

  it("shows the screen the app gives each route", () => {
    const { centre, sent } = openPage("/settings");
    act(() => navigate({ name: "task", id: "t1" }));
    act(() => navigate({ name: "task", id: "t2" }));
    expect([centre(), opensOf(sent, "work.task")]).toEqual(["", [{ id: "t1" }, { id: "t2" }]]);
    act(() => navigate({ name: "settings" }));
    expect(centre()).toBe("Settings");
  });

  it("reads the agent its address names, once for its screen and its Details", () => {
    const { sent } = openPage("/agents/agent_1");
    act(() => navigate({ name: "agent", id: "agent_2" }));
    expect(opensOf(sent, "agent")).toEqual([{ id: "agent_1" }, { id: "agent_2" }]);
  });

  it("shows only the pairing form while this browser is unpaired, then the screen its address names", () => {
    const { fake, heading, rail, centre } = openPage("/settings");
    act(() => fake.unpair());
    const unpaired = [heading(), rail()];
    act(() => fake.pair());
    expect([unpaired, rail(), centre()]).toEqual([["Pair this browser", false], true, "Settings"]);
  });

  it("holds the live agents in the rail, read once, on every screen", () => {
    const { sent } = openPage("/needs-you");
    act(() => navigate({ name: "settings" }));
    expect(opensOf(sent, "agents")).toEqual([{ live: 200, ended: 0 }]);
  });

  it("says once, in one toast that stays, which stored settings can't be used and why", () => {
    openPage("/settings", { "bazhen.keyMap": "x", "bazhen.fontFamily": "" });
    act(() => navigate({ name: "needs-you" }));
    expect([...document.querySelectorAll(".toast-failure")].map((t) => t.textContent)).toEqual([
      "Some settings on this device can't be used. bazhen.keyMap: not JSON. bazhen.fontFamily: empty.Settings",
    ]);
  });

  it("applies a setting to the page and its next programs as it is chosen", () => {
    const { host, stored } = fakeHost();
    const app = createApp(fakeStores().client, host, STREAMS);
    const seen: unknown[] = [];
    const Reader = () => {
      seen.push(useStores().startTheme);
      const device = use(DeviceContext);
      return createElement("button", {
        id: "light",
        onClick: () => {
          device?.save("theme", "light");
          device?.save("terminalTheme", "light");
        },
      });
    };
    const root = createRoot(document.body.appendChild(document.createElement("div")));
    roots.push(root);
    act(() => root.render(createElement(app.Root, null, createElement(Reader))));
    act(() => document.getElementById("light")?.click());
    const { theme } = document.documentElement.dataset;
    delete document.documentElement.dataset["theme"];
    expect([seen.at(0), seen.at(-1), theme, stored.get("bazhen.theme")]).toEqual([
      null,
      "light",
      "light",
      "light",
    ]);
  });

  it("runs Needs you's signals once, across every move", () => {
    const { root, badges } = openPage("/needs-you");
    act(() => navigate({ name: "settings" }));
    act(() => navigate({ name: "needs-you" }));
    const moving = [...badges];
    act(() => root.unmount());
    expect([moving, badges]).toEqual([[], [0]]);
  });
});
