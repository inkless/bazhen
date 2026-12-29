// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import type { Async } from "../store/async.ts";
import {
  confirmedPlugin,
  pluginChange,
  pluginOffer,
  pluginRow,
  pluginsBody,
} from "./plugins.fixture.ts";
import {
  type PluginActions,
  type PluginRow,
  type Plugins,
  pluginWaits,
  usePluginActions,
  usePlugins,
} from "./plugins.ts";
import { fakeSubjects } from "./subjects.fixture.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
});

/** What the hooks answer over a fake client whose daemon answers `reply`. */
function mount(reply?: (path: string) => unknown) {
  const fake = fakeSubjects(reply);
  const seen: Async<Plugins>[] = [];
  const actions: PluginActions[] = [];
  const Probe = () => {
    seen.push(usePlugins());
    actions.push(usePluginActions());
    return null;
  };
  const root = createRoot(document.createElement("div"));
  roots.push(root);
  act(() => root.render(createElement(fake.Provide, null, createElement(Probe))));
  const doing = actions[0];
  if (doing === undefined) throw new Error("nothing rendered");
  return { fake, seen, actions: doing };
}

describe("usePlugins", () => {
  it("holds each plugin, the latest changes, how many more wait and what is wrong with the folder", () => {
    const { fake, seen } = mount();
    const body = pluginsBody([pluginRow()], [pluginChange()], { problems: ["it broke"], more: 2 });
    act(() => fake.view(1, body));
    expect([fake.opened(1).view, seen.at(-1)]).toEqual([
      "plugins",
      {
        status: "ready",
        stale: false,
        data: {
          problems: ["it broke"],
          more: 2,
          plugins: [pluginRow()],
          changes: [pluginChange()],
        },
      },
    ]);
  });
});

describe("pluginWaits", () => {
  it("is so of a plugin that is new, changed or confirmed as another than it holds, and of no other", () => {
    const states: PluginRow["state"][] = [
      "waiting",
      "confirmed",
      "changed",
      "missing",
      "unusable",
      "stopped",
    ];
    const which = (wontRun: string | null) =>
      states.filter((state) => pluginWaits(confirmedPlugin({ state, wontRun })));
    expect([which(null), which("it was changed")]).toEqual([
      ["waiting", "changed"],
      ["waiting", "confirmed", "changed"],
    ]);
  });
});

describe("usePluginActions", () => {
  it("confirms exactly the fingerprint it is given, and takes an empty answer as done", async () => {
    const { fake, actions } = mount(() => undefined);
    await actions.confirm("tickets", "ab");
    await actions.stop("tickets");
    expect(fake.sent.slice(-2)).toMatchObject([
      { type: "act", path: "/v1/plugins/tickets/confirm", body: { fingerprint: "ab" } },
      { type: "act", path: "/v1/plugins/tickets/stop", body: {} },
    ]);
  });

  it("reads what confirming would confirm, beside what is confirmed", async () => {
    const { fake, actions } = mount(() => pluginOffer());
    expect(await actions.offer("tickets")).toEqual(pluginOffer());
    expect(fake.sent.at(-1)).toEqual({ type: "get", path: "/v1/plugins/tickets/offer" });
  });
});
