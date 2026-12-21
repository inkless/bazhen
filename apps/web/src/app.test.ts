// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import { createApp } from "./app.tsx";
import { useHost } from "./host/hooks.ts";
import { type Host, browserHost } from "./host/host.ts";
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
