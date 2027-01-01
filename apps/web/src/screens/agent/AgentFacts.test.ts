// @vitest-environment happy-dom
import { act, createElement } from "react";
import { afterEach, describe, expect, it } from "vitest";
import { fakeSubjects } from "../../subjects/subjects.fixture.ts";
import { AgentFacts } from "./AgentFacts.tsx";
import { agentDetails, listedLauncher } from "./agent.fixture.ts";
import { clear, draw } from "./page.fixture.ts";
import { TOLD } from "../presets/agent-text.fixture.ts";

afterEach(clear);

/** The name of each fact drawn. */
const facts = (box: HTMLElement) => [...box.querySelectorAll("dt")].map((dt) => dt.textContent);

const onRename = () => Promise.resolve(null);

describe("AgentFacts", () => {
  it("offers Connect beside why there is no connection, where its launcher has a command for that", async () => {
    const connect = ["devbox-up"];
    const devbox = listedLauncher({ name: "devbox", started: "yes", remote: true });
    const away = "The way to that computer is closed.";
    const drawn = [
      [{ ...devbox, connect }, away] as const,
      [devbox, away] as const,
      [{ ...devbox, connect }, null] as const,
    ].map(([launcher, why]) => {
      const { Provide } = fakeSubjects(() => ({ state: "none" }));
      const props = { ...agentDetails({ agent: { away: why } }), launcher };
      const { box } = draw(Provide, { children: createElement(AgentFacts, props) });
      return box;
    });
    await act(async () => undefined);
    const offers = drawn.map(
      (box) =>
        [...box.querySelectorAll("button")].filter((b) => b.textContent === "Connect").length,
    );
    expect(offers).toEqual([1, 0, 0]);
  });

  it("names the agent after an @, whether it can be renamed or not", () => {
    const names = [onRename, undefined].map((rename) => {
      const { box } = draw(AgentFacts, { ...agentDetails(), onRename: rename });
      return box.querySelector(".agent-name-shown")?.textContent;
    });
    expect(names).toEqual(["agent @lark-3", "agent @lark-3"]);
  });

  it("leaves out what the agent hasn't reported, rather than drawing it as nothing", () => {
    const { box } = draw(
      AgentFacts,
      agentDetails({
        agent: { model: null, project: null, context: null, lastStartedAt: null },
      }),
    );
    expect(facts(box)).toEqual(["Name", "Harness", "Started as", "Started by", "Directory"]);
  });

  it("says the effort after the model, and nothing of one it doesn't know", () => {
    const said = ["high", null].map((effort) => {
      const { box } = draw(AgentFacts, agentDetails({ agent: { model: "Opus 5.6", effort } }));
      return box.querySelectorAll("dd")[2]?.textContent;
    });
    expect(said).toEqual(["Claude Code · Opus 5.6 · high effort", "Claude Code · Opus 5.6"]);
  });

  it("names an agent's launcher before its harness, whose memory isn't known before its first answer", () => {
    const unread = { context: null, tokensHeld: null };
    const agent = { launcher: "claude-gateway", model: "some-model", ...unread };
    const { box } = draw(AgentFacts, agentDetails({ agent }));
    const said = [...box.querySelectorAll("dd")].map((dd) => dd.textContent);
    expect([facts(box).slice(2, 6), said[2], said[5]]).toEqual([
      ["Harness", "Started as", "Started by", "Context"],
      "claude-gateway · Claude Code · some-model",
      "Not known yet",
    ]);
  });

  it("says why there is no percent through a launcher where none is to come", () => {
    const why = [
      { harness: "opencode", tokensHeld: null } as const,
      { harness: "opencode", tokensHeld: 85_000 } as const,
      { harness: "claude-code", tokensHeld: 142_400 } as const,
    ].map((of) => {
      const agent = { launcher: "some-launcher", context: null, ...of };
      const { box } = draw(AgentFacts, agentDetails({ agent }));
      const name = [...box.querySelectorAll("dt")].find((dt) => dt.textContent === "Context");
      return name?.nextElementSibling?.textContent;
    });
    expect(why).toEqual([
      "Not known yet",
      "85k tokens, of a size Bazhen doesn't know",
      "142k tokens, of a size Bazhen doesn't know",
    ]);
  });

  it("says what an agent waits on a person for, right under its name", () => {
    const waitsOn = "A session on its screen doesn't have this agent's mode yet.";
    const { box } = draw(AgentFacts, agentDetails({ agent: { waitsOn } }));
    expect([facts(box).slice(0, 2), box.querySelectorAll("dd")[1]?.textContent]).toEqual([
      ["Name", "Needs you"],
      waitsOn,
    ]);
  });

  it("says of one on another computer where it works there, and why that can't be reached", () => {
    const remote = { folder: "/workspace/app" };
    const away = "devbox's command ended.";
    const agent = { launcher: "devbox", harness: "opencode", remote, away } as const;
    const { box } = draw(AgentFacts, agentDetails({ agent }));
    const said = new Map(
      [...box.querySelectorAll("dt")].map((dt) => [
        dt.textContent,
        dt.nextElementSibling?.textContent,
      ]),
    );
    expect([
      box.querySelector("dd .remote-tag")?.closest("dd")?.previousElementSibling?.textContent,
      said.get("No connection"),
      said.get("Harness"),
      said.get("Directory"),
    ]).toEqual([
      "Name",
      away,
      "devbox · opencode · opus",
      "/workspace/app, on devboxBazhen sees only this agent's own session there.",
    ]);
  });

  it("says which project it is in, and the tokens its context holds beside how full it is", () => {
    const { box } = draw(AgentFacts, agentDetails());
    const said = new Map(
      [...box.querySelectorAll("dt")].map((dt) => [dt.textContent, dt.nextElementSibling]),
    );
    const context = said.get("Context");
    expect([
      said.get("Project")?.textContent,
      context?.querySelector(".meter-figure")?.textContent,
      context?.querySelector(".agent-context-sizes")?.textContent,
    ]).toEqual(["lark", "47% · 142k of 300k tokens", "Shortened at 300k, window 1M"]);
  });

  it("leads from what it was started as to the text it got, and says where today's is another", () => {
    const seen = [
      [TOLD.changed, "worker"],
      [TOLD.same, "worker"],
      [TOLD.gone, "worker"],
      [TOLD.noPreset, null],
      [TOLD.minimal, null],
      [TOLD.unkept, "worker"],
      [TOLD.unkept, null],
      [TOLD.worktreeOnly, null],
      [TOLD.nothing, null],
    ] as const;
    const said = seen.map(([answer, preset]) => {
      const told = { status: "ready", answer } as const;
      const { box } = draw(AgentFacts, agentDetails({ agent: { preset, told, startedBy: null } }));
      const fact = [...box.querySelectorAll("dt")].find((dt) => dt.textContent === "Started as");
      const dd = fact?.nextElementSibling;
      const link = dd?.querySelector("a");
      return [dd?.textContent?.trim(), link?.textContent, link?.getAttribute("href")];
    });
    const to = "/agents/agent_lark3/told";
    expect(said).toEqual([
      ["Worker changed since", "Worker", to],
      ["Worker", "Worker", to],
      ["Worker", "Worker", to],
      ["Standard", "Standard", to],
      ["Minimal", "Minimal", to],
      ["Worker", "Worker", to],
      ["Standard", "Standard", to],
      ["Minimal", "Minimal", to],
      ["Minimal Bazhen told it nothing", undefined, undefined],
    ]);
  });

  it("links to each task it holds by its short id, which the link says before its title", () => {
    const tasks = [
      { taskId: "task_1", shortId: "LK-214", title: "Sync" },
      { taskId: "task_2", shortId: null, title: "Merge" },
    ];
    const { box } = draw(AgentFacts, agentDetails({ agent: { tasks, startedBy: null } }));
    const said = [...box.querySelectorAll("dd")].slice(1, 3).map((dd) => dd.textContent);
    const links = [...box.querySelectorAll('dd a[href^="/tasks/"]')].map((a) => [
      a.textContent,
      a.getAttribute("href"),
    ]);
    expect([facts(box).slice(0, 4), said, links]).toEqual([
      ["Name", "Task", "Task", "Project"],
      ["LK-214 Sync", "Merge"],
      [
        ["LK-214 Sync", "/tasks/LK-214"],
        ["Merge", "/tasks/task_2"],
      ],
    ]);
  });

  it("says where an agent keeps its own notes after its project, and that nothing is there yet", () => {
    const said = [true, false].map((isEmpty) => {
      const notes = { folder: "notes/printer-setup", presetFolder: null, isEmpty };
      const { box } = draw(AgentFacts, agentDetails({ agent: { notes } }));
      return [facts(box).slice(1, 3), box.querySelectorAll("dd")[2]?.textContent];
    });
    expect(said).toEqual([
      [["Project", "Notes"], "notes/printer-setupnothing in it yet"],
      [["Project", "Notes"], "notes/printer-setup"],
    ]);
  });

  it("has no line for the notes of an agent that has no folder, where none can be set", () => {
    const notes = { folder: null, presetFolder: null, isEmpty: false };
    const lines = [undefined, onRename].map((set) => {
      const { box } = draw(AgentFacts, { ...agentDetails({ agent: { notes } }), onSetNotes: set });
      return facts(box).slice(1, 3);
    });
    expect(lines).toEqual([
      ["Project", "Harness"],
      ["Project", "Notes"],
    ]);
  });

  it("links to the agent that started it, and says You for one the person did", () => {
    const by = agentDetails();
    const { box, again } = draw(AgentFacts, by);
    const said = [[...box.querySelectorAll("dd a")].at(-1)?.getAttribute("href")];
    again(agentDetails({ agent: { startedBy: null } }));
    said.push([...box.querySelectorAll("dd")].find((dd) => dd.textContent === "You")?.textContent);
    expect(said).toEqual(["/agents/agent_lead", "You"]);
  });
});
