import { describe, expect, it } from "vitest";
import {
  AgentState,
  TerminalState,
  agentLabelCases,
  type Agent,
  type StateSnapshot,
} from "@bazhen/protocol/web";
import { TONES } from "@bazhen/web-ui/tone.ts";
import {
  STATE_TONE,
  agentActions,
  agentBack,
  agentLabel,
  agentLabelOf,
  dashboardView,
  fleetListDrawn,
  defaultNamePreview,
  fleetOrder,
  groupFleet,
  observedRows,
  pastChoices,
  restartNote,
  seeAgent,
  themeRespawn,
} from "./model.ts";

let serial = 0;
/** An id of the protocol's shape: a prefix and 32 hex digits, version 7. */
const newId = <P extends string>(prefix: P) =>
  `${prefix}_0190000000007000800000000000${String(++serial).padStart(4, "0")}` as const;

const environmentId = newId("env");

const agentIn = (project: string, state: AgentState = "running", over: Partial<Agent> = {}) => ({
  id: newId("agent"),
  name: project,
  environmentId,
  harness: "claude-code" as const,
  project,
  cwd: `/work/${project}`,
  state,
  terminalId: newId("term"),
  generation: 0,
  externalRef: { environmentId, kind: "claude-session" as const, id: "s" },
  exit: null,
  theme: "dark" as const,
  themes: ["light" as const, "dark" as const],
  attachCommand: "bazhen terminals attach term_1",
  commands: [],
  resumable: true,
  canOpenShell: false,
  launchedBy: null,
  listening: false,
  headline: null,
  needsRestart: null,
  role: null,
  promptChanged: false,
  labels: {},
  startRequestedAt: null,
  starting: null,
  lastStartedAt: null,
  model: null,
  permissionMode: null,
  ...over,
});

const snapshot = (agents: Agent[], waitingOn: Agent[] = []): StateSnapshot => ({
  epoch: "e",
  eventId: 1,
  environments: [{ id: environmentId, kind: "local", host: "laptop" }],
  agents,
  shells: [],
  tasks: [],
  assignments: [],
  notices: [],
  observed: [],
  attention: waitingOn.map((a) => ({
    id: newId("attn"),
    agentId: a.id,
    state: "open" as const,
    closeReason: null,
    summary: "Run tests?",
    kind: "approval" as const,
    taskId: null,
    messageId: null,
    openedAt: "2026-11-12T00:00:00.000Z",
    actions: ["allow" as const, "deny" as const],
    detail: null,
  })),
  messages: [],
});

describe("restartNote", () => {
  it("names the holder to end, how to tell it is that holder, and what to do once it has", () => {
    expect([
      restartNote({ holderPid: 4243, served: false }, "relaunch"),
      restartNote({ holderPid: null, served: false }, "restart"),
    ]).toEqual([
      "Runs on a holder whose protocol this version of Bazhen doesn't speak, older or newer, so " +
        "it can't be served here. That holder keeps running until its process is ended: check " +
        "that `ps -o comm=,lstart= -p 4243` shows a command ending in bazhen-holder, started no " +
        "later than this terminal, then end that process. Then relaunch it to run on a current " +
        "holder.",
      "Runs on a holder whose protocol this version of Bazhen doesn't speak, older or newer, so " +
        "it can't be served here. That holder keeps running until its process is ended. Then " +
        "restart it to run on a current holder.",
    ]);
  });

  it("says a holder this build still serves works, and only asks for a restart", () => {
    expect(restartNote({ holderPid: 4243, served: true }, "relaunch")).toBe(
      "Runs on a holder of an older protocol, which this version of Bazhen still serves, though " +
        "not in full. Close it and relaunch it to run on a current holder.",
    );
  });
});

describe("agentActions", () => {
  it("opens only an agent whose terminal the runtime still holds", () => {
    expect([
      agentActions(agentIn("p", "running")).open,
      agentActions(agentIn("p", "lost", { attachCommand: null })).open,
    ]).toEqual([true, false]);
  });

  it("shows the daemon's commands, and close on a lost agent as remove", () => {
    expect([
      agentActions(agentIn("p", "exited", { commands: ["close", "respawn"] })).buttons,
      agentActions(agentIn("p", "lost", { commands: ["close", "relaunch"] })).buttons,
      agentActions(agentIn("p", "lost", { commands: ["close"] })).buttons,
      agentActions(agentIn("p", "running", { commands: ["close", "signal"] })).buttons,
    ]).toEqual([["respawn", "close"], ["relaunch", "remove"], ["remove"], ["close"]]);
  });
});

describe("groupFleet", () => {
  it("puts agents that need you, and their projects, first; the rest as launched", () => {
    const [a1, a2, b1, c1] = [
      agentIn("alpha"),
      agentIn("alpha"),
      agentIn("beta"),
      agentIn("gamma"),
    ];
    const fleet = groupFleet(snapshot([a1, a2, b1, c1], [a2, c1]), false);
    expect(
      fleet.groups.map((g) => [
        g.environment.host,
        g.projects.map((p) => [p.name, p.rows.map((r) => r.agent.id)]),
      ]),
    ).toEqual([
      [
        "laptop",
        [
          ["alpha", [a2.id, a1.id]],
          ["gamma", [c1.id]],
          ["beta", [b1.id]],
        ],
      ],
    ]);
  });

  it("leaves ended agents out unless asked, and counts them", () => {
    const agents = [
      agentIn("p"),
      agentIn("p", "closed"),
      agentIn("p", "failed"),
      agentIn("p", "lost"),
    ];
    const count = (showEnded: boolean) => {
      const fleet = groupFleet(snapshot(agents), showEnded);
      return [fleet.groups[0]?.projects[0]?.rows.length, fleet.hidden];
    };
    expect([count(false), count(true)]).toEqual([
      [2, 2],
      [4, 0],
    ]);
  });
});

describe("fleetOrder", () => {
  it("lists the agents as the fleet draws them, those that need you first", () => {
    const [a1, a2, b1] = [agentIn("alpha"), agentIn("alpha"), agentIn("beta")];
    expect(fleetOrder(groupFleet(snapshot([b1, a1, a2], [a2]), false))).toEqual([
      a2.id,
      a1.id,
      b1.id,
    ]);
  });
});

describe("agentBack", () => {
  it("goes back to the agent shown before this one, and from a view that is none, to the last", () => {
    const seen = [null, "a", null, "b", "b"].reduce(seeAgent, { last: null, before: null });
    expect([agentBack(seen, "b"), agentBack(seen, null)]).toEqual(["a", "b"]);
    expect(agentBack({ last: null, before: null }, null)).toBeNull();
  });
});

/** An activity signal its harness reported, with `value`. */
const activity = (value: "idle" | "waiting_input" | "working" | "needs_approval") => ({
  value,
  source: "native" as const,
  confidence: 1,
  observedAt: "2026-11-13T00:00:00.000Z",
});

describe("agentLabel", () => {
  it("names a live agent by its name alone, which no other live agent holds", () => {
    const a = agentIn("web", "running", { name: "reviewer" });
    expect([
      agentLabel(a),
      agentLabel({ ...a, state: "lost" }),
      agentLabel({ ...a, state: "exited" }),
    ]).toEqual(["reviewer", "reviewer", "reviewer"]);
  });

  it("adds an ended agent's short id, since a live agent may hold its name now", () => {
    const a = agentIn("web", "closed", { name: "reviewer" });
    expect([agentLabel(a), agentLabel({ ...a, state: "failed" })]).toEqual([
      `reviewer (${a.id.slice(-6)})`,
      `reviewer (${a.id.slice(-6)})`,
    ]);
  });

  it("names an agent from a daemon that gave it no name by its project and short id", () => {
    const a = agentIn("web", "running", { name: "" });
    expect(agentLabel(a)).toBe(`web (${a.id.slice(-6)})`);
  });

  it("labels each agent as the daemon's view builders do", () => {
    const cases = agentLabelCases();
    const live = cases.filter((c) => !c.ended);
    const ended = cases.filter((c) => c.ended);
    expect([
      ...live.map((c) => agentLabel({ ...c, state: "running" })),
      ...ended.map((c) => agentLabel({ ...c, state: "closed" })),
    ]).toEqual([...live, ...ended].map((c) => c.label));
  });
});

describe("agentLabelOf", () => {
  it("labels the agent an id names, and an id the snapshot doesn't hold by its short id", () => {
    const a = agentIn("web", "running", { name: "reviewer" });
    const gone = newId("agent");
    expect([agentLabelOf([a], a.id), agentLabelOf([a], gone)]).toEqual([
      "reviewer",
      `agent ${gone.slice(-6)}`,
    ]);
  });
});

/** A message `from` sent `to`, as the daemon observed it. */
const sent = (from: Agent, to: Agent, summary: string, accepted = true) => ({
  id: newId("obs"),
  from: from.id,
  to: to.id,
  summary,
  accepted,
  at: "2026-11-12T00:00:00.000Z",
});

describe("observedRows", () => {
  it("lists what an agent sent and was sent, newest first, each by the other agent's name", () => {
    const [me, peer, other] = [agentIn("me"), agentIn("dev-27"), agentIn("other")];
    const state = {
      agents: [me, peer, other],
      observed: [
        sent(me, peer, "first"),
        sent(peer, other, "elsewhere"),
        sent(peer, me, "back", false),
      ],
    };
    expect(observedRows(state, me.id).map((r) => [r.with, r.summary, r.accepted])).toEqual([
      ["From dev-27", "back", false],
      ["To dev-27", "first", true],
    ]);
  });
});

describe("pastChoices", () => {
  it("offers each past conversation by its title, else its id's start, and shows a held one by its holder but unchosen", () => {
    const holder = agentIn("web");
    const unnamed = agentIn("api", "running", { name: "" });
    const at = "2026-12-01T09:30:00.000Z";
    expect(
      pastChoices(
        [
          {
            id: "4b8a3c21-6f0e-4d2a-9c7b-1e5f0a2d3c4b",
            title: "Fix the login",
            updatedAt: at,
            heldBy: null,
          },
          {
            id: "019a8f3c-5b7e-7d21-9f4a-0c1e2d3b4a52",
            title: null,
            updatedAt: at,
            heldBy: holder.id,
          },
          {
            id: "0f0f0f0f-0000-4000-8000-000000000001",
            title: "Docs",
            updatedAt: at,
            heldBy: unnamed.id,
          },
        ],
        [holder, unnamed],
      ),
    ).toEqual([
      {
        value: "4b8a3c21-6f0e-4d2a-9c7b-1e5f0a2d3c4b",
        label: "Fix the login · 2026-12-01",
        held: false,
      },
      {
        value: "019a8f3c-5b7e-7d21-9f4a-0c1e2d3b4a52",
        label: "019a8f3c · 2026-12-01 · open in web",
        held: true,
      },
      {
        value: "0f0f0f0f-0000-4000-8000-000000000001",
        label: `Docs · 2026-12-01 · open in ${unnamed.id}`,
        held: true,
      },
    ]);
  });
});

describe("defaultNamePreview", () => {
  it("names a launch in an absolute directory after its last part, as the daemon's default does", () => {
    expect([
      defaultNamePreview("/work/playground"),
      defaultNamePreview("/work/playground/"),
      defaultNamePreview("/work/my app (old)"),
      defaultNamePreview("/"),
      defaultNamePreview("/work/playground/.."),
      defaultNamePreview("/work/../web"),
    ]).toEqual([
      "playground-<n>",
      "playground-<n>",
      "my-app-old-<n>",
      "agent-<n>",
      "agent-<n>",
      "web-<n>",
    ]);
  });

  it("can't say the project of a directory the daemon resolves, so it doesn't guess", () => {
    expect([
      defaultNamePreview("~/work/web"),
      defaultNamePreview("web"),
      defaultNamePreview(""),
    ]).toEqual(["<project>-<n>", "<project>-<n>", "<project>-<n>"]);
  });
});

describe("themeRespawn", () => {
  it("allows an exited agent, and a running one only between turns as its harness reports it", () => {
    const resumable = true;
    expect([
      themeRespawn({ state: "exited", resumable }),
      themeRespawn({ state: "running", resumable, activity: activity("idle") }),
      themeRespawn({ state: "running", resumable, activity: activity("waiting_input") }),
      themeRespawn({ state: "running", resumable, activity: activity("working") }),
      themeRespawn({ state: "running", resumable, activity: activity("needs_approval") }),
      themeRespawn({ state: "running", resumable }),
    ]).toEqual([
      null,
      null,
      "Waiting on your answer in its terminal",
      "Mid-turn: wait for it to finish",
      "Mid-turn: wait for it to finish",
      "Can't tell whether it's mid-turn",
    ]);
  });

  it("allows none whose session has no conversation to resume, rather than stop it for nothing", () => {
    expect([
      themeRespawn({ state: "exited", resumable: false }),
      themeRespawn({ state: "running", resumable: false, activity: activity("idle") }),
    ]).toEqual(["No conversation to resume yet", "No conversation to resume yet"]);
  });
});

describe("dashboardView", () => {
  const nothing = { selected: null, shell: null, inbox: false, tasks: false, task: null };
  const agent = agentIn("bazhen");

  it("shows an agent its link names as one thing before the state has said what agents there are", () => {
    expect(dashboardView({ ...nothing, selected: agent.id }, null)).toBe("item");
  });

  it("shows the agent once the state lists it, and the fleet once the state doesn't", () => {
    const linked = { ...nothing, selected: agent.id };
    expect([dashboardView(linked, [agent]), dashboardView(linked, [agentIn("other")])]).toEqual([
      "item",
      "fleet",
    ]);
  });

  it("shows the inbox, the tasks, a task and a shell as one thing whether or not the state is in", () => {
    const linked = [
      { ...nothing, inbox: true },
      { ...nothing, tasks: true },
      { ...nothing, task: newId("task") },
      { ...nothing, shell: newId("term") },
    ];
    expect(linked.flatMap((s) => [dashboardView(s, null), dashboardView(s, [])])).toEqual(
      Array.from({ length: 8 }, () => "item"),
    );
  });

  it("shows the fleet for a link that names nothing", () => {
    expect([dashboardView(nothing, null), dashboardView(nothing, [agent])]).toEqual([
      "fleet",
      "fleet",
    ]);
  });
});

describe("STATE_TONE", () => {
  it.each([...new Set([...AgentState.options, ...TerminalState.options])])(
    "gives the protocol's %s state one of the tones",
    (state) => {
      expect(TONES).toContain(STATE_TONE[state]);
    },
  );
});

describe("fleetListDrawn", () => {
  it("draws the fleet's list beside an item, and on one pane only while no item is shown", () => {
    const cases = [
      fleetListDrawn("item", false),
      fleetListDrawn("fleet", false),
      fleetListDrawn("fleet", true),
      fleetListDrawn("item", true),
    ];
    expect(cases).toEqual([true, true, true, false]);
  });
});
