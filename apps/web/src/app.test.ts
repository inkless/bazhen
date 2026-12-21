// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { createApp } from "./app.tsx";
import { useHost } from "./host/hooks.ts";
import { fakeHost } from "./host/host.fixture.ts";
import { type Host, browserHost } from "./host/host.ts";
import { navigate } from "./shell/router.tsx";
import { fakeStores } from "./store/stores.fixture.ts";
import { useNeedsYou } from "./subjects/needs-you.ts";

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
  const app = createApp(fake.stores.client, host);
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

  it("closes every view its screens opened when disposed", () => {
    const { fake, app } = start();
    app.dispose();
    expect(fake.sent.map((sent) => sent.type)).toEqual(["open", "close"]);
  });
});

/** The app's whole page at `path`, over a fake client and host, drawn into the document. */
function openPage(path: string) {
  window.history.replaceState(null, "", path);
  const fake = fakeStores();
  const host = fakeHost();
  const app = createApp(fake.stores.client, host.host);
  const container = document.body.appendChild(document.createElement("div"));
  const root = createRoot(container);
  roots.push(root);
  act(() => root.render(createElement(app.Page)));
  const centre = () => container.querySelector("main")?.textContent ?? "";
  return { root, badges: host.badges, centre, entries: window.history.length };
}

describe("the page", () => {
  beforeEach(() => document.body.replaceChildren());

  it("opens on Needs you in place of /, adding no history entry", () => {
    const { entries } = openPage("/");
    const current = document.querySelector('nav a[aria-current="page"]');
    expect([
      window.location.pathname,
      window.history.length - entries,
      current?.textContent,
    ]).toEqual(["/needs-you", 0, expect.stringContaining("Needs you")]);
  });

  it("writes a path in its route's own spelling", () => {
    openPage("/tasks/");
    expect(window.location.pathname).toBe("/tasks");
  });

  it("says when no screen is at a path no route takes", () => {
    const { centre } = openPage("/nowhere");
    expect([window.location.pathname, centre()]).toEqual([
      "/nowhere",
      expect.stringContaining("Nothing is at this address."),
    ]);
  });

  it("shows the screen the app gives each route", () => {
    const { centre } = openPage("/settings");
    const shown = [centre()];
    act(() => navigate({ name: "task", id: "t1" }));
    shown.push(centre());
    expect(shown).toEqual(["Settings aren't here yet.", "Tasks aren't here yet."]);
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
