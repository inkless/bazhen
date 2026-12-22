// @vitest-environment happy-dom
import { act, createElement, useState } from "react";
import { afterEach, describe, expect, it } from "vitest";
import { wireCard, wireId } from "../agent/agent.fixture.ts";
import { mounted } from "../needs-you/needs.fixture.ts";
import { shellBody, shellsBody, wireShell } from "../shells/shells.fixture.ts";
import { StartAgent } from "./StartAgent.tsx";

const { mount, unmount } = mounted();
afterEach(unmount);

const ID = wireId("agent", 4);
const STARTED = { agentId: ID, terminalId: null, eventIds: [] };

const refused = (code: string | null, message: string) =>
  Promise.reject(Object.assign(new Error(message), { problem: { code, message } }));

/** The dialog, open, and a button that opens it again. */
function Page() {
  const [isOpen, setOpen] = useState(true);
  return createElement(
    "div",
    null,
    createElement("button", { type: "button", onClick: () => setOpen(true) }, "Again"),
    createElement(StartAgent, {
      isOpen,
      onOpenChange: setOpen,
      onStarted: (go) => {
        setOpen(false);
        go();
      },
    }),
  );
}

const noAnswer = () => refused("invalid_request", "");

/** Draws the page; each launch is answered by `reply`, and all else by `others`, given its path. */
function open(reply: () => unknown, others: (path: string) => unknown = noAnswer) {
  window.history.replaceState(null, "", "/needs-you");
  const page = mount((path) => (path === "/v1/agents" ? reply() : others(path)));
  page.render(createElement(Page));
  const launches = () =>
    page.fake.sent.flatMap((s) => (s.type === "act" && s.path === "/v1/agents" ? [s] : []));
  return { launches, fake: page.fake };
}

const field = (label: string) =>
  [...document.querySelectorAll("label")]
    .find((l) => l.textContent?.startsWith(label))
    ?.querySelector("input");

/** Types `text` in the field `label` names, as React hears it. */
const type = (label: string, text: string) =>
  act(() => {
    const input = field(label);
    // Past React's own setter on the element, which would hide the change from it.
    Reflect.set(HTMLInputElement.prototype, "value", text, input);
    input?.dispatchEvent(new Event("input", { bubbles: true }));
  });

const button = (label: string) =>
  [...document.querySelectorAll<HTMLButtonElement>("button")].find((b) =>
    b.textContent?.startsWith(label),
  );

/** Presses `label`'s button and lets what it asked settle. */
const press = (label: string) =>
  act(async () => {
    button(label)?.click();
    await new Promise((resolve) => setTimeout(resolve, 0));
  });

const alerts = () =>
  [...document.querySelectorAll('.start-agent [role="alert"]')].map((e) => e.textContent);
/** Whether the field `label` names is marked wrong, and the words that describe it. */
const wrong = (label: string) => {
  const input = field(label);
  const by = input?.getAttribute("aria-describedby");
  return [
    input?.getAttribute("aria-invalid"),
    by == null ? null : document.getElementById(by)?.textContent,
  ];
};
const dialogs = () => document.querySelectorAll("[role=dialog]").length;

/** Shell `n`, opened in `cwd` after those of a lower number. */
const at = (n: number, cwd: string) => wireShell(n, { cwd, openedAt: `2026-12-20T10:0${n}:00Z` });

/** Answers the shells view with `rows`. */
function list(fake: ReturnType<typeof open>["fake"], ...rows: ReturnType<typeof at>[]) {
  const asked = fake.sent.filter((s) => s.type === "open").filter((s) => s.view === "shells");
  for (const { sub } of asked) act(() => fake.view(sub, shellsBody(rows)));
}

const recent = () =>
  [...document.querySelectorAll('[role="group"] button')].map((b) => b.textContent);

/** Draws the page, whose reads of a shell wait until each is answered, by its shell's number. */
function openReads() {
  const waiting = new Map<string, PromiseWithResolvers<unknown>>();
  const { fake } = open(
    () => STARTED,
    (path) => {
      const read = Promise.withResolvers<unknown>();
      waiting.set(path, read);
      return read.promise;
    },
  );
  const settle = (n: number, how: (read: PromiseWithResolvers<unknown>) => void) =>
    act(async () => {
      const read = waiting.get(`/v1/views/shell?id=${wireId("term", n)}`);
      expect(read).toBeDefined();
      if (read !== undefined) how(read);
      await new Promise((resolve) => setTimeout(resolve, 0));
    });
  const reads = {
    answer: (n: number, cwd: string) =>
      settle(n, (read) => read.resolve({ at: 1, body: shellBody(n, { cwd }) })),
    fail: (n: number, message: string) =>
      settle(n, (read) =>
        read.reject(Object.assign(new Error(message), { problem: { code: "not_found", message } })),
      ),
  };
  return { fake, reads };
}

describe("StartAgent", () => {
  it("can't start until there is a directory", () => {
    open(() => STARTED);
    const before = button("Start")?.disabled;
    type("Directory", "~/src/lark");
    expect([before, button("Start")?.disabled]).toEqual([true, false]);
  });

  it("starts what was chosen, with no name when none was typed", async () => {
    const { launches } = open(() => STARTED);
    type("Directory", " ~/src/lark ");
    await act(async () =>
      document.querySelector<HTMLInputElement>('input[type="radio"][value="codex"]')?.click(),
    );
    await press("Start");
    expect(launches().map((l) => l.body)).toEqual([{ harness: "codex", cwd: "~/src/lark" }]);
  });

  it("closes once started, says so, and opens the new agent's page", async () => {
    open(() => STARTED);
    type("Directory", "~/src/lark");
    type("Name", "wren");
    await press("Start");
    expect([
      dialogs(),
      document.querySelector(".toast")?.textContent,
      window.location.pathname,
    ]).toEqual([0, expect.stringContaining("Started wren."), `/agents/${ID}`]);
  });

  it("says the name the daemon gave an agent started with none", async () => {
    const body = { fields: {}, lists: { agent: [wireCard({ id: ID, name: "lark-4" })] } };
    const { fake } = open(
      () => STARTED,
      () => ({ at: 1, body }),
    );
    type("Directory", "~/src/lark");
    await press("Start");
    expect([
      fake.sent.filter((s) => s.type === "get").map((s) => s.path),
      document.querySelector(".toast")?.textContent,
    ]).toEqual([[`/v1/views/agent?id=${ID}`], expect.stringContaining("Started lark-4.")]);
  });

  it("says why a start was refused, and keeps what was typed", async () => {
    open(() => refused("invalid_request", "~/src/lrk does not exist"));
    type("Directory", "~/src/lrk");
    type("Name", "wren");
    await press("Start");
    expect([alerts(), field("Directory")?.value, field("Name")?.value]).toEqual([
      ["~/src/lrk does not exist"],
      "~/src/lrk",
      "wren",
    ]);
  });

  it("gives an unanswered start the same key when tried again unchanged", async () => {
    const { launches } = open(() => refused(null, "couldn't reach the daemon"));
    type("Directory", "~/src/lark");
    await press("Start");
    await press("Start");
    const [first, second] = launches();
    expect([launches().length, second?.key]).toEqual([2, first?.key]);
  });

  it("gives a start changed since, or one refused, a key of its own", async () => {
    const answers = [
      refused(null, "couldn't reach the daemon"),
      refused("launch_failed", "claude isn't installed"),
      refused("launch_failed", "claude isn't installed"),
    ];
    for (const answer of answers) answer.catch(() => undefined);
    const { launches } = open(() => answers.shift());
    type("Directory", "~/src/lark");
    await press("Start");
    type("Directory", "~/src/wren");
    await press("Start");
    await press("Start");
    expect(new Set(launches().map((l) => l.key)).size).toBe(3);
  });

  it("asks nothing for a name no agent can have, and says why", async () => {
    const { launches } = open(() => STARTED);
    type("Directory", "~/src/lark");
    type("Name", "two words");
    await press("Start");
    expect([launches().length, alerts()]).toEqual([0, [expect.stringContaining("a name is")]]);
  });

  it("stays open under Escape while a start is on its way", async () => {
    open(() => new Promise(() => undefined));
    type("Directory", "~/src/lark");
    await press("Start");
    await act(async () => {
      const init = { key: "Escape", bubbles: true, cancelable: true };
      document.querySelector("[role=dialog]")?.dispatchEvent(new KeyboardEvent("keydown", init));
    });
    expect(dialogs()).toBe(1);
  });

  it("marks the field a refusal is about, and says why with it", async () => {
    const answers = [
      refused("invalid_request", "~/src/lrk does not exist"),
      refused("conflict", "another agent is named wren"),
      refused("launch_failed", "claude isn't installed"),
    ];
    for (const answer of answers) answer.catch(() => undefined);
    open(() => answers.shift());
    type("Directory", "~/src/lrk");
    type("Name", "wren");
    const seen = [];
    for (let i = 0; i < 3; i++) {
      await press("Start");
      seen.push([wrong("Directory"), wrong("Name")]);
    }
    const fine = ["false", null];
    expect(seen).toEqual([
      [["true", "~/src/lrk does not exist"], fine],
      [fine, ["true", "another agent is named wren"]],
      [fine, fine],
    ]);
  });

  it("offers the folders of the shells opened last, and takes the whole of the one pressed", async () => {
    const whole = "/src/d/whose/rest/the/list/cut";
    const { fake, reads } = openReads();
    list(fake, at(1, "/src/a"), at(2, "/src/b"), at(3, "/src/c"), at(4, "/src/d"), at(5, "/src/c"));
    const offered = recent();
    await press("/src/d");
    await reads.answer(4, whole);
    expect([offered, field("Directory")?.value]).toEqual([["/src/c", "/src/d", "/src/b"], whole]);
  });

  it("offers two folders the list may have cut alike as two", () => {
    const { fake } = openReads();
    const cut = `/src/${"long/".repeat(39)}`;
    list(fake, at(1, cut), at(2, cut));
    expect(recent()).toEqual([cut, cut]);
  });

  it("drops the read of an older press that answers after the newer one", async () => {
    const { fake, reads } = openReads();
    list(fake, at(1, "/src/a"), at(2, "/src/b"));
    await press("/src/a");
    await press("/src/b");
    await reads.answer(2, "/src/b");
    await reads.answer(1, "/src/a");
    expect(field("Directory")?.value).toBe("/src/b");
  });

  it("drops the read of an older press that answers before the newer one", async () => {
    const { fake, reads } = openReads();
    list(fake, at(1, "/src/a"), at(2, "/src/b"));
    await press("/src/a");
    await press("/src/b");
    await reads.answer(1, "/src/a");
    const between = [field("Directory")?.value, button("Start")?.disabled];
    await reads.answer(2, "/src/b");
    expect([between, field("Directory")?.value]).toEqual([["", true], "/src/b"]);
  });

  it("says nothing of a dropped read that fails late", async () => {
    const { fake, reads } = openReads();
    list(fake, at(1, "/src/a"), at(2, "/src/b"));
    await press("/src/a");
    await press("/src/b");
    await reads.answer(2, "/src/b");
    await reads.fail(1, "no such shell");
    expect([alerts(), field("Directory")?.value]).toEqual([[], "/src/b"]);
  });

  it("keeps a directory typed while a folder is read", async () => {
    const { fake, reads } = openReads();
    list(fake, at(1, "/src/a"));
    await press("/src/a");
    type("Directory", "~/typed");
    await reads.answer(1, "/src/a");
    expect(field("Directory")?.value).toBe("~/typed");
  });

  it("can't start while a folder is read", async () => {
    const { fake, reads } = openReads();
    list(fake, at(1, "/src/a"));
    type("Directory", "~/typed");
    await press("/src/a");
    const during = button("Start")?.disabled;
    await reads.answer(1, "/src/a");
    expect([during, button("Start")?.disabled]).toEqual([true, false]);
  });

  it("says why a folder can't be had, and leaves Directory as it was, not marked wrong", async () => {
    const { fake, reads } = openReads();
    list(fake, at(1, "/src/a"));
    type("Directory", "~/typed");
    await press("/src/a");
    await reads.fail(1, "no such shell");
    expect([alerts(), field("Directory")?.value, wrong("Directory")]).toEqual([
      [expect.stringContaining("no such shell")],
      "~/typed",
      ["false", null],
    ]);
  });

  it("starts from an empty form each time it opens", async () => {
    open(() => STARTED);
    type("Directory", "~/src/lark");
    await press("Cancel");
    const closed = dialogs();
    await press("Again");
    expect([closed, field("Directory")?.value]).toEqual([0, ""]);
  });
});
