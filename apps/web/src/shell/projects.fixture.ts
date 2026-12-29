import type { AgentListRow, ViewBody } from "@bazhen/protocol/web";
import type { Project } from "./project.tsx";
import { wireId } from "../subjects/subjects.fixture.ts";

/** Projects by name, in the fleet's order, each with the numbers of its live agents. */
export type Groups = readonly (readonly [project: string, agents: readonly number[]])[];

const row = (n: number, project: string, needsYou: boolean, pinned: boolean): AgentListRow => ({
  id: wireId("agent", n),
  label: `agent-${n}`,
  name: `agent-${n}`,
  project,
  harness: "claude-code",
  state: "running",
  activity: "working",
  background: null,
  needsYou,
  pinned,
  shells: { total: 0, busy: 0 },
  startOverdueAt: null,
  startPhase: null,
  remote: false,
  headline: null,
  stateChangedAt: "2026-12-20T10:00:00.000Z",
  contextUsedPercent: null,
  model: null,
  labels: {},
});

/**
 * The fleet view's body with `groups`, the agents numbered in `needing` waiting on the person,
 * `unread` more live that it leaves out, and those numbered in `pinned` pinned.
 */
export const projectsBody = (
  groups: Groups,
  needing: readonly number[] = [],
  unread = 0,
  pinned: readonly number[] = [],
): ViewBody => ({
  fields: { liveCount: groups.flatMap(([, ns]) => ns).length + unread },
  lists: {
    groups: groups.map(([project, ns]) => ({
      id: `grp_${project}`,
      environmentId: wireId("env", 1),
      project,
      agentIds: ns.map((n) => wireId("agent", n)),
    })),
    agents: groups.flatMap(([project, ns]) =>
      ns.map((n) => row(n, project, needing.includes(n), pinned.includes(n))),
    ),
  },
});

/** A project the person made, by its number, its name and its folder; or No project. */
export type Listed = readonly [n: number, name: string, folder?: string] | "none";

/** No project's id, the same in every daemon. */
export const NONE_ID = "proj_01900000000070008000000000000000";

/** The home folder the projects' view says the daemon has. */
export const HOME = "/home/ana";

/** The projects' view's body with `projects`, and No project last where they don't say its place. */
export const rowsBody = (projects: readonly Listed[]): ViewBody => ({
  fields: { home: HOME, projectCount: projects.filter((one) => one !== "none").length },
  lists: {
    projects: (projects.includes("none") ? projects : [...projects, "none" as const]).map(
      (one) => ({
        ...(one === "none"
          ? { id: NONE_ID, name: "", folder: "" }
          : {
              id: wireId("proj", one[0]),
              name: one[1],
              folder: one[2] ?? `/made/${one[1]}`,
              prefix: one[1].slice(0, 2).toUpperCase(),
            }),
        worktrees: true,
        createdAt: "2026-12-20T10:00:00.000Z",
      }),
    ),
  },
});

/** A project the person made, first of theirs, with the agents numbered in `agents` live. */
export const aProject = (name: string, agents: readonly number[] = []): Project => ({
  id: `proj-${name}`,
  name,
  folder: `/made/${name}`,
  isNone: false,
  place: 1,
  agents: agents.map((n) => row(n, name, false, false)),
});

/** No project, with the agents numbered in `agents` live. */
export const noProject = (agents: readonly number[] = []): Project => ({
  ...aProject("No project", agents),
  id: NONE_ID,
  folder: "",
  isNone: true,
});
