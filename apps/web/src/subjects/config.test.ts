// @vitest-environment happy-dom
import type { ViewBody } from "@bazhen/protocol/web";
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import type { Async } from "../store/async.ts";
import { configBody } from "./config.fixture.ts";
import { type ConfigFile, useConfigFile, useReloadConfig } from "./config.ts";
import { fakeSubjects } from "./subjects.fixture.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
});

/** What the hook answers once the daemon serves `body`, and the view it opened. */
function read(body: ViewBody) {
  const fake = fakeSubjects();
  const seen: Async<ConfigFile>[] = [];
  const Probe = () => {
    seen.push(useConfigFile());
    return null;
  };
  const root = createRoot(document.createElement("div"));
  roots.push(root);
  act(() => root.render(createElement(fake.Provide, null, createElement(Probe))));
  act(() => fake.view(1, body));
  return [fake.opened(1).view, seen.at(-1)];
}

const ready = (data: ConfigFile) => ["config", { status: "ready", stale: false, data }];

describe("useConfigFile", () => {
  it("holds where each mistake is and what waits for a restart, with how many there are", () => {
    const mistake = { line: 12, setting: "memory.remind_at" };
    const body = configBody([mistake], ["daemon.port"], { mistakeCount: 21, waitingCount: 22 }, [
      "computers",
    ]);
    expect(read(body)).toEqual(
      ready({
        unread: false,
        mistakes: [{ id: "0", ...mistake }],
        mistakeCount: 21,
        waiting: [{ id: "0", setting: "daemon.port" }],
        waitingCount: 22,
        unused: ["computers"],
      }),
    );
  });

  it("says a file couldn't be read", () => {
    const none = { mistakes: [], mistakeCount: 0, waiting: [], waitingCount: 0, unused: [] };
    expect(read(configBody([], [], { unread: true }))).toEqual(ready({ unread: true, ...none }));
  });

  it("counts the rows themselves when this build can't read the counts", () => {
    const { lists } = configBody([{ line: 3, setting: null }], ["daemon.port", "daemon.web_port"]);
    expect(read({ fields: {}, lists })).toEqual(
      ready({
        unread: false,
        mistakes: [{ id: "0", line: 3, setting: null }],
        mistakeCount: 1,
        waiting: [
          { id: "0", setting: "daemon.port" },
          { id: "1", setting: "daemon.web_port" },
        ],
        waitingCount: 2,
        unused: [],
      }),
    );
  });
});

describe("useReloadConfig", () => {
  it.each([true, false])(
    "asks for the reload and answers if it was applied: %s",
    async (applied) => {
      const fake = fakeSubjects(() => ({ applied }));
      const reloads: (() => Promise<boolean>)[] = [];
      const Probe = () => {
        reloads.push(useReloadConfig());
        return null;
      };
      const root = createRoot(document.createElement("div"));
      roots.push(root);
      act(() => root.render(createElement(fake.Provide, null, createElement(Probe))));
      expect(await reloads.at(-1)?.()).toBe(applied);
      expect(fake.sent.at(-1)).toMatchObject({ type: "act", path: "/v1/config/reload", body: {} });
    },
  );
});
