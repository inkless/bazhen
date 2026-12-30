// @vitest-environment happy-dom
import type { ViewBody } from "@bazhen/protocol/web";
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import type { Async } from "../store/async.ts";
import { fakeSubjects } from "./subjects.fixture.ts";
import { thisBazhen, update, updatesBody } from "./updates.fixture.ts";
import { type Updates, useUpdates } from "./updates.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
});

/** What the hook answers once the daemon serves `body`, and the view it opened. */
function read(body: ViewBody) {
  const fake = fakeSubjects();
  const seen: Async<Updates>[] = [];
  const Probe = () => {
    seen.push(useUpdates());
    return null;
  };
  const root = createRoot(document.createElement("div"));
  roots.push(root);
  act(() => root.render(createElement(fake.Provide, null, createElement(Probe))));
  act(() => fake.view(1, body));
  return [fake.opened(1).view, seen.at(-1)];
}

const ready = (data: Updates) => ["updates", { status: "ready", stale: false, data }];

describe("useUpdates", () => {
  it("holds whether Bazhen looks and the newer version", () => {
    const nothing = { installed: null, going: null, failure: null };
    const said = { looking: "on", newer: update(), this: thisBazhen(), ...nothing } as const;
    expect(read(updatesBody(update(), "on", thisBazhen()))).toEqual(ready(said));
  });

  it("knows of nothing where this build can't read what another daemon says", () => {
    const body = { fields: { looking: "weekly", newer: null }, lists: {} };
    expect(read(body)).toEqual(ready({ looking: "never", newer: null, this: null }));
  });
});
