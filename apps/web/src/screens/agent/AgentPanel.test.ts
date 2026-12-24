// @vitest-environment happy-dom
import { act, createElement } from "react";
import { afterEach, describe, expect, it } from "vitest";
import { mounted } from "../needs-you/needs.fixture.ts";
import { AgentPanel } from "./AgentPanel.tsx";
import { NOW, agentBody, listedLauncher, wireCard, wireId, wireShell } from "./agent.fixture.ts";
import { buttons, press } from "./page.fixture.ts";

const { mount, unmount } = mounted();
afterEach(unmount);

function panel(body = agentBody()) {
  const page = mount(() => ({ agentId: wireId("agent", 1), eventIds: [] }));
  page.render(createElement(AgentPanel, { id: wireId("agent", 1), now: NOW }));
  act(() => page.fake.view(1, body));
  return page;
}

const named = () => buttons().map((button) => button.textContent);

/** The last fact Details has: its name, and what it says. */
const lastFact = () => [
  [...document.querySelectorAll(".agent-facts dt")].at(-1)?.textContent,
  [...document.querySelectorAll(".agent-facts dd :is(code, .agent-cwd)")].at(-1)?.textContent,
];

/** Details once a view that had answered fails: the reason said, its facts, its buttons. */
const failing = (reason: "unavailable" | "not_found") => {
  const { fake } = panel();
  act(() => fake.tell({ type: "gone", sub: 1, gen: fake.opened(1).gen, reason }));
  const seen = [
    document.querySelector("[role=alert]")?.textContent,
    document.querySelector(".agent-details dl")?.textContent?.startsWith("Name"),
    named(),
  ];
  unmount();
  return seen;
};

/** Answers each read of the launchers with the next of `lists`, and refuses all else with `error`. */
const refusingStarts = (lists: object[], error: Error) => (path: string) =>
  path === "/v1/launchers" ? { launchers: [lists.shift()], problem: null } : Promise.reject(error);

const posted = (sent: ReturnType<typeof mount>["fake"]["sent"]) =>
  sent.flatMap((s) => (s.type === "act" ? [s.body] : []));

const respawn = () =>
  act(async () =>
    [...document.querySelectorAll("button")].find((b) => b.textContent === "Respawn")?.click(),
  );

describe("AgentPanel", () => {
  it("names each shell a close would end, by its label if it has no name, leaving out one already closing", () => {
    const shells = [
      wireShell(1, "pnpm dev"),
      wireShell(2, null),
      wireShell(3, null, { state: "closing" }),
      wireShell(4, null, { name: null, label: "lark" }),
    ];
    panel(agentBody({ shells, fields: { shellCount: 6 } }));
    press("Close…");
    expect([
      [...document.querySelectorAll(".agent-close-shells label")].map((l) => l.textContent),
      document.body.textContent?.includes("2 more of its shells close too."),
    ]).toEqual([["Keep shell 1 (pnpm dev is running)", "Keep shell 2", "Keep lark"], true]);
  });

  it("names the agent that started it, or says another did when the daemon has no name for it", () => {
    const said = [{}, { launchedByLabel: null }].map((over) => {
      panel(agentBody({ card: wireCard(over) }));
      const link = document.querySelector(".agent-facts a");
      const seen = [link?.textContent, link?.getAttribute("href")];
      unmount();
      return seen;
    });
    const href = `/agents/${wireId("agent", 2)}`;
    expect(said).toEqual([
      ["lark-lead", href],
      ["Another agent", href],
    ]);
  });

  it("reads an agent's launcher anew at each start, and reads none for an agent without one", async () => {
    const lists = [listedLauncher(), listedLauncher({ started: "yes" })];
    const page = mount(() => ({
      launchers: [listedLauncher({ name: "x" }), lists.shift()],
      problem: null,
    }));
    const show = (over: object) =>
      act(async () => page.fake.view(1, agentBody({ card: wireCard(over) })));
    page.render(createElement(AgentPanel, { id: wireId("agent", 1), now: NOW }));
    const seen = [];
    for (const over of [
      {},
      { launcher: "claude-gateway" },
      { launcher: "claude-gateway", generation: 4 },
    ]) {
      await show(over);
      const reads = page.fake.sent.filter((s) => s.type === "get").length;
      seen.push([reads, document.querySelector(".agent-launcher")?.textContent]);
    }
    expect(seen).toEqual([
      [0, undefined],
      [1, "Respawn runs wrapper claude, and your agents can use it too."],
      [2, undefined],
    ]);
  });

  it("shows what an agent's launcher has become once a start through it as it was is refused", async () => {
    const lists = [
      listedLauncher({ started: "yes", digest: "1".repeat(64) }),
      listedLauncher({ started: "changed", digest: "2".repeat(64), command: ["moved", "claude"] }),
    ];
    const changed = Object.assign(new Error(), {
      problem: { code: "launcher_changed", message: "it runs `moved claude` now" },
    });
    const page = mount(refusingStarts(lists, changed));
    page.render(createElement(AgentPanel, { id: wireId("agent", 1), now: NOW }));
    await act(async () =>
      page.fake.view(1, agentBody({ card: wireCard({ launcher: "claude-gateway" }) })),
    );
    const before = document.querySelector(".agent-launcher")?.textContent;
    await respawn();
    const after = document.querySelector(".agent-launcher")?.textContent;
    await respawn();
    const sent = posted(page.fake.sent);
    expect([before, after, sent]).toEqual([
      undefined,
      expect.stringContaining(
        "has changed since you last started it. Respawn now runs moved claude",
      ),
      [
        expect.objectContaining({ launcherDigest: "1".repeat(64) }),
        expect.objectContaining({ launcherDigest: "2".repeat(64) }),
      ],
    ]);
  });

  it("says an agent's launcher couldn't be read, beside what would start it", async () => {
    const page = mount(() =>
      Promise.reject(
        Object.assign(new Error(), { problem: { code: "unavailable", message: "no answer" } }),
      ),
    );
    page.render(createElement(AgentPanel, { id: wireId("agent", 1), now: NOW }));
    await act(async () =>
      page.fake.view(1, agentBody({ card: wireCard({ launcher: "claude-gateway" }) })),
    );
    expect(document.querySelector(".agent-launcher")?.textContent).toBe(
      "Couldn't read its launcher: no answer",
    );
  });

  it("offers no command for an agent with no generation to name", () => {
    panel(
      agentBody({ card: wireCard({ generation: null, terminalId: null, terminalState: null }) }),
    );
    expect(named().filter((name) => name !== "Rename")).toEqual(["Agent messages none"]);
  });

  it("says why its view failed over what it had, and offers nothing of an agent that is gone", () => {
    expect([failing("unavailable"), failing("not_found")]).toEqual([
      [
        "the daemon can't build this view now",
        true,
        ["Rename", "Respawn", "Close…", "Agent messages none"],
      ],
      ["what this view shows no longer exists", true, ["Agent messages none"]],
    ]);
  });

  it("offers no Rename once the agent has ended", () => {
    panel(agentBody({ card: wireCard({ state: "closed", commands: [] }) }));
    expect(named()).toEqual(["Agent messages none"]);
  });

  it("says how to attach to its terminal after its directory, unless it can't be or is gone", () => {
    const command = "bazhen terminals attach term_1";
    const said = [command, null].map((attachCommand) => {
      const { fake } = panel(agentBody({ card: wireCard({ attachCommand }) }));
      const before = lastFact();
      act(() => fake.tell({ type: "gone", sub: 1, gen: fake.opened(1).gen, reason: "not_found" }));
      const seen = [before, lastFact()];
      unmount();
      return seen;
    });
    const directory = ["Directory", "/home/ada/src/lark"];
    expect(said).toEqual([
      [["Attach", command], directory],
      [directory, directory],
    ]);
  });

  it("asks for what is pressed, of the agent as it was seen", async () => {
    const { fake } = panel();
    await act(async () => press("Respawn"));
    expect(fake.sent.filter((s) => s.type === "act")).toEqual([
      {
        type: "act",
        path: `/v1/agents/${wireId("agent", 1)}/respawn`,
        body: { generation: 3 },
        key: "key-1",
      },
    ]);
  });
});
