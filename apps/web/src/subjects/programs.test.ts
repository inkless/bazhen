// @vitest-environment happy-dom
import type { ProgramRow, ProgramState, ViewBody } from "@bazhen/protocol/web";
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import type { Async } from "../store/async.ts";
import {
  type ProgramActions,
  type Programs,
  useProgramActions,
  usePrograms,
  waits,
} from "./programs.ts";
import { fakeSubjects, wireId } from "./subjects.fixture.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
});

const row = (id: string, state: ProgramState): ProgramRow => ({
  id,
  state,
  changed: [],
  problem: null,
  file: "~/alert.sh",
  timeLimitSeconds: 10,
  confirmation: null,
  altered: false,
});

const CHANGE = {
  id: "1",
  name: "notify",
  stopped: false,
  file: "~/alert.sh",
  at: "2026-12-23T10:00:00.000Z",
  deviceId: wireId("dev", 1),
  deviceName: "Phone",
  devicePairedAt: "2026-12-20T10:00:00.000Z",
};

const BODY: ViewBody = {
  fields: {
    problem: "programs isn't a table",
    mayAct: true,
    asked: "You are asked until you answer.",
    askedFile: "~/answers.toml",
  },
  lists: { programs: [{ ...row("notify", "changed") }], changes: [CHANGE] },
};

/** What the hooks answer over a fake client whose daemon answers `reply`. */
function mount(reply?: (path: string) => unknown) {
  const fake = fakeSubjects(reply);
  const seen: Async<Programs>[] = [];
  const actions: ProgramActions[] = [];
  const Probe = () => {
    seen.push(usePrograms());
    actions.push(useProgramActions());
    return null;
  };
  const root = createRoot(document.createElement("div"));
  roots.push(root);
  act(() => root.render(createElement(fake.Provide, null, createElement(Probe))));
  const doing = actions[0];
  if (doing === undefined) throw new Error("nothing rendered");
  return { fake, seen, actions: doing };
}

describe("usePrograms", () => {
  it("holds each program, the latest changes and what is wrong with the table", () => {
    const { fake, seen } = mount();
    act(() => fake.view(1, BODY));
    expect([fake.opened(1).view, seen.at(-1)]).toEqual([
      "programs",
      {
        status: "ready",
        stale: false,
        data: {
          problem: "programs isn't a table",
          mayAct: true,
          asked: "You are asked until you answer.",
          askedFile: "~/answers.toml",
          programs: [row("notify", "changed")],
          changes: [CHANGE],
        },
      },
    ]);
  });
});

describe("waits", () => {
  it("is so of a program that is new or changed, and of no other", () => {
    const states: ProgramState[] = [
      "unconfirmed",
      "changed",
      "confirmed",
      "stopped",
      "unusable",
      "unnamed",
    ];
    expect(states.filter((state) => waits(row("notify", state)))).toEqual([
      "unconfirmed",
      "changed",
    ]);
    const altered = states.map((state) => ({ ...row("notify", state), altered: true }));
    expect(altered.filter(waits).map(({ state }) => state)).toEqual([
      "unconfirmed",
      "changed",
      "confirmed",
    ]);
  });
});

describe("useProgramActions", () => {
  it("confirms exactly the digest it is given, and takes an empty answer as done", async () => {
    const { fake, actions } = mount(() => undefined);
    await actions.confirm("notify", "ab");
    await actions.stop("notify");
    expect(fake.sent.slice(-2)).toMatchObject([
      { type: "act", path: "/v1/programs/notify/confirm", body: { digest: "ab" } },
      { type: "act", path: "/v1/programs/notify/stop", body: {} },
    ]);
  });

  it("reads what confirming would confirm, beside what is confirmed", async () => {
    const now = { file: "~/alert.sh", timeLimitSeconds: 10, text: "#!/bin/sh\n", means: null };
    const offer = { name: "notify", digest: "0".repeat(64), now, confirmed: null, altered: false };
    const { fake, actions } = mount(() => offer);
    expect(await actions.offer("notify")).toEqual(offer);
    expect(fake.sent.at(-1)).toEqual({ type: "get", path: "/v1/programs/notify/offer" });
  });

  it("answers what a tried program printed and how it ended", async () => {
    const ran = { exitCode: 3, problem: null, stdout: "one\n", stderr: "odd\n" };
    const { fake, actions } = mount(() => ran);
    expect(await actions.tryNow("notify")).toEqual(ran);
    expect(fake.sent.at(-1)).toMatchObject({ type: "act", path: "/v1/programs/notify/try" });
  });
});
