// @vitest-environment happy-dom
import { act, createElement, use } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { createApp } from "./app.tsx";
import { ProblemError } from "./client/http.ts";
import { useHost } from "./host/hooks.ts";
import { fakeHost } from "./host/host.fixture.ts";
import { type Host, browserHost } from "./host/host.ts";
import { DeviceContext } from "./shell/device-settings.ts";
import { followOpenFiles, openFiles } from "./shell/open-files.ts";
import { needRow, needsBody } from "./screens/needs-you/needs.fixture.ts";
import { navigate, navigateInstead } from "./shell/router.tsx";
import type { Route } from "./shell/routes.ts";
import { fakeStores } from "./store/stores.fixture.ts";
import { useNeedsYou } from "./subjects/needs-you.ts";
import type { LeadOf } from "./terminal/links.ts";
import {
  CopyContext,
  DeviceKeysContext,
  LeadsContext,
  SettingsContext,
} from "./terminal/streams.ts";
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

/** What a daemon that has no agent answers of one. */
const noAgent = () =>
  Promise.reject(
    new ProblemError({ code: "not_found", message: "no such agent", retryable: false }),
  );

/** An app over a fake client of its own, which `answer` answers, and `host`, rendering `Screen`. */
function start(host: Host = browserHost(), answer?: (path: string) => unknown) {
  const fake = fakeStores(answer);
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

  it("forgets the file last open at an agent the daemon has no more, as the page reaches it", async () => {
    const stop = followOpenFiles();
    const { fake } = start(browserHost(), noAgent);
    navigate({ name: "agent", id: "gone", file: "x.md" });
    const before = openFiles.agents();
    fake.up();
    await act(async () => {});
    const after = openFiles.agents();
    stop();
    expect([before, after]).toEqual([["gone"], []]);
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
    stored.set("bazhen.fontFamily", "Iosevka");
    stored.set("bazhen.keyMap", '{"ctrl+j":"x"}');
    const app = createApp(fakeStores().client, host, STREAMS);
    const seen: unknown[] = [];
    const Reader = () => {
      seen.push([use(SettingsContext).fontFamily, [...use(DeviceKeysContext)]]);
      return null;
    };
    const root = createRoot(document.createElement("div"));
    roots.push(root);
    act(() => root.render(createElement(app.Root, null, createElement(Reader))));
    expect(seen).toEqual([['"Iosevka"', [["ctrl+j", "x"]]]]);
  });

  it("hands its terminals the host's clipboard, and none where the page has none", async () => {
    const { host, copied } = fakeHost();
    const handed = [host, { ...host, capabilities: new Set<never>() }].map((on) => {
      const app = createApp(fakeStores().client, on, STREAMS);
      const seen: unknown[] = [];
      const Reader = () => {
        const copy = use(CopyContext);
        seen.push(copy !== null);
        void copy?.("text");
        return null;
      };
      const root = createRoot(document.createElement("div"));
      roots.push(root);
      act(() => root.render(createElement(app.Root, null, createElement(Reader))));
      return seen;
    });
    expect([handed, copied]).toEqual([[[true], [false]], ["text"]]);
  });

  it("opens an address of this Bazhen in place and any other outside, once it knows its own", () => {
    window.history.replaceState(null, "", "/shells/term_1");
    const { host, opened } = fakeHost();
    const fake = fakeStores();
    const app = createApp(fake.stores.client, host, STREAMS);
    const handed: LeadOf[] = [];
    const Reader = () => {
      handed.push(use(LeadsContext));
      return null;
    };
    const root = createRoot(document.createElement("div"));
    roots.push(root);
    act(() => root.render(createElement(app.Root, null, createElement(Reader))));
    const open = (address: string) => {
      act(() => handed.at(-1)?.(address)?.open());
      return [window.location.pathname, opened.splice(0)];
    };
    const task = "http://localhost:7900/tasks/LK-1";
    const before = open(task);
    act(() => fake.served("http://127.0.0.1:7900"));
    expect([before, open("https://a.example/"), open(task), open("file:///etc/passwd")]).toEqual([
      ["/shells/term_1", [task]],
      ["/shells/term_1", ["https://a.example/"]],
      ["/tasks/LK-1", []],
      ["/tasks/LK-1", []],
    ]);
    expect(window.history.state).toEqual({ from: "/shells/term_1" });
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
    expect(opensOf(sent, "agent")).toEqual([
      { id: "agent_1", observed: 0 },
      { id: "agent_2", observed: 0 },
    ]);
  });

  it("shows only the pairing form while this browser is unpaired, then the screen its address names", () => {
    const { fake, heading, rail, centre } = openPage("/settings");
    act(() => fake.unpair());
    const unpaired = [heading(), rail()];
    act(() => fake.pair());
    expect([unpaired, rail(), centre()]).toEqual([["Pair this browser", false], true, "Settings"]);
  });

  it("holds the live agents, read once, on every screen, Settings with no rail for them included", () => {
    const { sent } = openPage("/needs-you");
    act(() => navigate({ name: "settings" }));
    expect(document.querySelector('nav[aria-label="Rail"]')).toBeNull();
    act(() => navigate({ name: "tasks" }));
    expect(opensOf(sent, "agents")).toEqual([{ live: 200 }]);
  });

  it("marks no card of Needs you where that came up by itself, as focus is taken there, and does for a move", () => {
    const { fake } = openPage("/tasks");
    const come = (go: () => void) => {
      act(go);
      act(() => fake.view(fake.subOf("needs_you"), needsBody([needRow("a")])));
      const on = document.activeElement;
      return [on?.getAttribute("role"), on?.closest("[data-need]") !== null];
    };
    const byItself = come(() => navigateInstead({ name: "needs-you" }));
    act(() => navigate({ name: "tasks" }));
    const [, byMove] = come(() => navigate({ name: "needs-you" }));
    expect([byItself, byMove]).toEqual([["region", false], true]);
  });

  it("draws the rail beside every screen but Settings", () => {
    openPage("/needs-you");
    const routes: Route[] = [
      { name: "needs-you" },
      { name: "agent", id: "agent_1" },
      { name: "shell", id: "term_1" },
      { name: "tasks" },
      { name: "task", id: "t1" },
      { name: "task-file", id: "t1", path: "plan.md" },
      { name: "notebook-file", path: "tasks/LK-214/plan.md" },
      { name: "settings" },
    ];
    const without = routes.filter((route) => {
      act(() => navigate(route));
      return document.querySelector('nav[aria-label="Rail"]') === null;
    });
    expect(without).toEqual([{ name: "settings" }]);
  });

  it("says once, in one toast that stays, which stored settings can't be used and why", () => {
    openPage("/settings", { "bazhen.keyMap": "x", "bazhen.fontFamily": "" });
    act(() => navigate({ name: "needs-you" }));
    expect([...document.querySelectorAll(".toast-failure")].map((t) => t.textContent)).toEqual([
      "Some settings on this device can't be used. bazhen.keyMap: not JSON: line 1 needs a { to start with. bazhen.fontFamily: empty.Settings",
    ]);
  });

  it("applies a setting as it is chosen", () => {
    const { host, stored } = fakeHost();
    const app = createApp(fakeStores().client, host, STREAMS);
    const seen: unknown[] = [];
    const Reader = () => {
      seen.push([...use(DeviceKeysContext)]);
      const device = use(DeviceContext);
      return createElement("button", {
        id: "save",
        onClick: () => device?.save("keyMap", '{"ctrl+j":"x"}'),
      });
    };
    const root = createRoot(document.body.appendChild(document.createElement("div")));
    roots.push(root);
    act(() => root.render(createElement(app.Root, null, createElement(Reader))));
    act(() => document.getElementById("save")?.click());
    expect([seen.at(0), seen.at(-1), stored.get("bazhen.keyMap")]).toEqual([
      [],
      [["ctrl+j", "x"]],
      '{"ctrl+j":"x"}',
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
