// @vitest-environment happy-dom
import type { ViewBody } from "@bazhen/protocol/web";
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import { configBody } from "../../subjects/config.fixture.ts";
import { fakeSubjects } from "../../subjects/subjects.fixture.ts";
import { ConfigFile } from "./ConfigFile.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
  document.body.replaceChildren();
});

const settle = () => act(() => new Promise((resolve) => setTimeout(resolve, 0)));

/** The section over a daemon that serves `body` and answers a reload with `answer`. */
async function open(body: ViewBody, answer?: () => unknown) {
  const fake = fakeSubjects(answer, () => ({ body }));
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  roots.push(root);
  act(() => root.render(createElement(fake.Provide, null, createElement(ConfigFile))));
  await settle();
  const acted = () => fake.sent.flatMap((sent) => (sent.type === "act" ? [sent.path] : []));
  const serve = (next: ViewBody) => act(() => fake.view(1, next));
  return { acted, serve };
}

const button = () => document.querySelector("button");
const press = async () => {
  act(() => button()?.click());
  await settle();
};
const READS = "Bazhen reads config.toml when it starts and when you press Reload.";
/** What the section says past the line that is always there. */
const said = () => {
  const [first, ...rest] = [...document.querySelectorAll("section p")].map((p) => p.textContent);
  expect(first).toBe(READS);
  return rest;
};

const PLACE = { line: 12, setting: "memory.remind_at" };
const applied = (is: boolean) => () => ({ applied: is });
/** What the section says of a file that has `mistake`, one alone. */
const mistaken = (mistake: string) =>
  `config.toml has ${mistake}, so nothing changed. Run bazhen config check to see what's wrong, then fix it and press Reload.`;

describe("config.toml in Settings", () => {
  it("says when the file is read, and says that a reload took effect only once one did", async () => {
    const { acted } = await open(configBody([]), applied(true));
    expect([said(), acted()]).toEqual([[], []]);
    await press();
    expect([said(), acted()]).toEqual([
      ["Reloaded: config.toml is in effect."],
      ["/v1/config/reload"],
    ]);
  });

  it("has no button in a browser that isn't paired, and says where there is one", async () => {
    await open(configBody([], [], { mayReload: false }));
    expect([button(), document.querySelector("section p")?.textContent]).toEqual([
      null,
      "Bazhen reads config.toml when it starts and when you press Reload in a paired browser.",
    ]);
  });

  it("says how many mistakes there are and where, as far as each has a place", async () => {
    await open(
      configBody([
        PLACE,
        { line: 14, setting: null },
        { line: null, setting: "agents.shell" },
        { line: null, setting: null },
      ]),
    );
    expect(said()).toEqual([
      "config.toml has 4 mistakes, so nothing changed: line 12 (memory.remind_at), line 14, agents.shell. Run bazhen config check to see what's wrong, then fix them and press Reload.",
    ]);
  });

  it.each([
    [PLACE, "a mistake on line 12 (memory.remind_at)"],
    [{ line: null, setting: "agents.shell" }, "a mistake in agents.shell"],
    [{ line: null, setting: null }, "a mistake"],
  ])("says where the one mistake is, if it has a place: %o", async (place, words) => {
    await open(configBody([place]));
    expect(said()).toEqual([mistaken(words)]);
  });

  it("says a file couldn't be read", async () => {
    await open(configBody([], [], { unread: true }));
    expect(said()).toEqual([
      "config.toml can't be read, so nothing changed. Run bazhen config apply to see why.",
    ]);
  });

  it.each([
    [1, "This change takes effect after a restart: daemon.port."],
    [4, "These changes take effect after a restart: daemon.port, and 3 more."],
  ])("names what waits for a restart, before and after a reload: %i", async (count, words) => {
    await open(configBody([], ["daemon.port"], { waitingCount: count }), applied(true));
    const before = said();
    await press();
    expect([before, said()]).toEqual([[words], [`Reloaded. ${words}`]]);
  });

  it("never says that a reload took effect while the file has a mistake", async () => {
    const { serve } = await open(configBody([]), applied(false));
    await press();
    expect(said()).toEqual([]);
    serve(configBody([PLACE]));
    expect(said()).toEqual([mistaken("a mistake on line 12 (memory.remind_at)")]);
  });

  it("stops saying that a reload took effect once a later one from elsewhere didn't", async () => {
    const { serve } = await open(configBody([]), applied(true));
    await press();
    serve(configBody([PLACE]));
    expect(said()).toEqual([mistaken("a mistake on line 12 (memory.remind_at)")]);
  });

  it("says why a reload couldn't be asked for", async () => {
    await open(configBody([]), () => Promise.reject(new Error("couldn't reach the daemon")));
    await press();
    expect(said()).toEqual(["couldn't reach the daemon"]);
  });
});
