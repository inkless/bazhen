// @vitest-environment happy-dom
import type { ViewBody } from "@bazhen/protocol/web";
import { type FunctionComponent, act, createElement, createRef, useState } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it, vi } from "vitest";
import { configBody } from "../../subjects/config.fixture.ts";
import { fakeSubjects } from "../../subjects/subjects.fixture.ts";
import { ConfigAskContext } from "../../shell/frame.ts";
import { ConfigFile, ConfigProblem } from "./ConfigFile.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
  document.body.replaceChildren();
});

const settle = () => act(() => new Promise((resolve) => setTimeout(resolve, 0)));

/** `Drawn`, the section unless named, over a daemon that serves `body` and answers a reload with `answer`. */
async function open(body: ViewBody, answer?: () => unknown, Drawn: FunctionComponent = ConfigFile) {
  const fake = fakeSubjects(answer, () => ({ body }));
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  roots.push(root);
  act(() => root.render(createElement(fake.Provide, null, createElement(Drawn))));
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

  it("leads up to Computers for what [computers] in the file did", async () => {
    await open(configBody([], [], {}, ["computers"]));
    expect(said()).toEqual([
      "[computers] does nothing any more, so you can delete it. Messages with another computer are turned on above, under Computers.",
    ]);
  });

  it("says why a reload couldn't be asked for", async () => {
    await open(configBody([]), () => Promise.reject(new Error("couldn't reach the daemon")));
    await press();
    expect(said()).toEqual(["couldn't reach the daemon"]);
  });
});

/** The section in a frame whose reload can be asked for from elsewhere, by the button after it. */
function InFrame() {
  const [isAsked, setAsked] = useState(false);
  return createElement(
    ConfigAskContext,
    { value: { isAsked, take: () => setAsked(false) } },
    createElement(ConfigFile),
    createElement("button", { id: "elsewhere", onClick: () => setAsked(true) }),
  );
}
const ask = () => act(() => document.getElementById("elsewhere")?.click());

describe("a reload of config.toml that is asked for from Go to or a menu", () => {
  it("goes once, as Reload does, and is brought into sight with what is wrong", async () => {
    const seen: (string | undefined)[] = [];
    vi.spyOn(Element.prototype, "scrollIntoView").mockImplementation(function (this: Element) {
      seen.push(this.querySelector("h2")?.textContent);
    });
    const { acted, serve } = await open(configBody([]), applied(false), InFrame);
    ask();
    const isPending = button()?.getAttribute("data-pending") !== null;
    await settle();
    serve(configBody([PLACE]));
    vi.restoreAllMocks();
    expect([isPending, seen, acted()]).toEqual([true, ["config.toml"], ["/v1/config/reload"]]);
    expect(said()).toEqual([mistaken("a mistake on line 12 (memory.remind_at)")]);
    ask();
    await settle();
    expect(acted()).toHaveLength(2);
  });
});

/** The section below the line that says something is wrong in it, as Settings has them. */
const part = createRef<HTMLElement>();
const Both = () =>
  createElement(
    "div",
    null,
    createElement(ConfigProblem, { part }),
    createElement(ConfigFile, { ref: part }),
  );
/** What stands above the section. */
const above = () =>
  [...document.querySelectorAll("p")].filter((p) => p.closest("section") === null);
const words = () => above().map((p) => p.textContent);

describe("the line at the head of Settings about config.toml", () => {
  it.each([
    [configBody([PLACE]), "config.toml has a mistake, so its last change isn't in effect. Show"],
    [
      configBody([PLACE, PLACE]),
      "config.toml has 2 mistakes, so its last change isn't in effect. Show",
    ],
    [
      configBody([], [], { unread: true }),
      "config.toml can't be read, so its last change isn't in effect. Show",
    ],
  ])("says in short what is wrong with the file: %#", async (body, line) => {
    await open(body, undefined, Both);
    expect(words()).toEqual([line]);
  });

  it("says nothing of a file in which only a change waits for a restart", async () => {
    await open(configBody([], ["daemon.port"]), undefined, Both);
    expect(words()).toEqual([]);
  });

  it("leads to the section, which takes focus", async () => {
    await open(configBody([PLACE]), undefined, Both);
    act(() => above()[0]?.querySelector("button")?.click());
    expect(document.activeElement).toBe(document.querySelector("section"));
  });

  it("goes once the file is mended", async () => {
    const { serve } = await open(configBody([PLACE]), undefined, Both);
    const before = words().length;
    serve(configBody([]));
    expect([before, words()]).toEqual([1, []]);
  });

  it("doesn't come up over a mistake found while Settings is open, which would move Reload", async () => {
    const { serve } = await open(configBody([]), applied(false), Both);
    await press();
    serve(configBody([PLACE]));
    expect([words(), said()]).toEqual([[], [mistaken("a mistake on line 12 (memory.remind_at)")]]);
  });
});
