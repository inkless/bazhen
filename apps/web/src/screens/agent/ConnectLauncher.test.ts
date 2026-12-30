// @vitest-environment happy-dom
import type { LauncherConnection } from "@bazhen/protocol/web";
import { act, createElement } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { fakeSubjects } from "../../subjects/subjects.fixture.ts";
import { ConnectLauncher } from "./ConnectLauncher.tsx";
import { listedLauncher } from "./agent.fixture.ts";
import { buttons, clear, draw, press } from "./page.fixture.ts";

beforeEach(() => vi.useFakeTimers());
afterEach(() => {
  clear();
  vi.useRealTimers();
});

const devbox = listedLauncher({
  name: "devbox",
  command: ["devbox-where"],
  connect: ["devbox-up"],
  remote: true,
  started: "yes",
});

const pass = (ms: number) => act(async () => vi.advanceTimersByTimeAsync(ms));

const refusal = (code: string, message: string) => () =>
  Promise.reject(Object.assign(new Error(message), { problem: { code, message } }));

/** Drawn over a daemon that gives each of `answers` in turn, the last one from then on. */
async function connecting(answers: (() => unknown)[]) {
  const { Provide } = fakeSubjects(() => (answers.length > 1 ? answers.shift() : answers[0])?.());
  const onAskAgain = vi.fn<() => void>();
  const props = { launcher: devbox, after: "Connected.", onAskAgain };
  const { box } = draw(Provide, { children: createElement(ConnectLauncher, props) });
  await pass(0);
  const drawn = () => [
    box.querySelector("p")?.textContent,
    buttons().map((button) => button.textContent),
  ];
  return { drawn, onAskAgain };
}

const stands = (connection: LauncherConnection) => () => connection;
const NONE = stands({ state: "none" });
const FIRST = stands({ state: "connecting", forSeconds: 0 });
const LOST = () => Promise.reject(new Error("no answer"));
const LATER = stands({ state: "connecting", forSeconds: 90 });

describe("ConnectLauncher", () => {
  it("goes on waiting while the daemon can't be reached", async () => {
    const { drawn } = await connecting([NONE, FIRST, LOST, refusal("unavailable", ""), LATER]);
    press("Connect");
    await pass(2500);
    const meanwhile = drawn();
    await pass(1000);
    expect([meanwhile, drawn()]).toEqual([
      ["Connecting to devbox… 0 s", []],
      ["Connecting to devbox… 1 min 30 s", []],
    ]);
  });

  it("ends the wait where the daemon refuses, as once the launcher is gone, and has it read again", async () => {
    const gone = refusal("invalid_request", "config.toml names no launcher devbox");
    const { drawn, onAskAgain } = await connecting([NONE, FIRST, gone]);
    press("Connect");
    await pass(1500);
    expect(drawn()).toEqual(["config.toml names no launcher devbox", ["Connect"]]);
    expect(onAskAgain).toHaveBeenCalledOnce();
  });

  it("offers Connect again where it stays after the way was opened", async () => {
    const { drawn } = await connecting([NONE, stands({ state: "connected" })]);
    press("Connect");
    await pass(1000);
    const first = drawn();
    await pass(30_000);
    expect([first, drawn()[1]]).toEqual([["Connected.", []], ["Connect"]]);
  });
});
