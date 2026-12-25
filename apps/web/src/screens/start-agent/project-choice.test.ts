import { describe, expect, it } from "vitest";
import { AgentListRow } from "@bazhen/protocol/web";
import { projectsBody } from "../../shell/projects.fixture.ts";
import type { Project } from "../../shell/project.tsx";
import { wireId } from "../../subjects/subjects.fixture.ts";
import { choiceOf, choicesOf, currentIn } from "./project-choice.ts";

/**
 * A project whose group is `grp_<name>`, with the agents numbered in `agents` live, saved as
 * project `n` if one is given.
 */
const live = (name: string, agents: readonly number[], n?: number): Project => ({
  id: `grp_${name}`,
  ...(n === undefined ? {} : { savedId: wireId("proj", n) }),
  name,
  agents: AgentListRow.array().parse(projectsBody([[name, agents]]).lists["agents"]),
});
const saved = (n: number, name: string) => ({
  id: wireId("proj", n),
  name,
  folder: `/src/${name}`,
  groupId: `grp_${name}`,
});
const said = (choices: ReturnType<typeof choicesOf>) =>
  choices.map(({ name, note, isOff = false }) => [name, note, isOff]);

describe("choicesOf", () => {
  it("lists saved and live projects by name, one that is both once", () => {
    const choices = choicesOf(
      [live("wren", [1, 2], 2), live("lark", [3])],
      [saved(1, "fern"), saved(2, "wren")],
    );
    expect(said(choices).slice(1)).toEqual([
      ["fern", "No agents running", false],
      ["lark", "1 agent", false],
      ["wren", "2 agents", false],
    ]);
  });

  it("lets a saved project be chosen once its last agent has gone, and no other", () => {
    const choices = choicesOf([live("lark", []), live("wren", [], 1)], [saved(1, "wren")]);
    expect(said(choices).slice(1)).toEqual([
      ["lark", expect.stringMatching(/^No live agent/), true],
      ["wren", "No agents running", false],
    ]);
  });
});

describe("currentIn", () => {
  it("finds a project chosen before it was saved under the id it has since", () => {
    const before = choicesOf([live("lark", [1])], []);
    const now = choicesOf([live("lark", [1], 1)], [saved(1, "lark")]);
    expect(before.slice(1).map((chosen) => currentIn(now, chosen))).toEqual([wireId("proj", 1)]);
  });
});

describe("choiceOf", () => {
  const nameless = { ...live("", [4]), name: "No project" };
  const projects = [live("fern", [], 1), live("lark", [1]), live("wren", []), nameless];
  const choices = choicesOf(projects, [saved(1, "fern")]);

  it("finds a saved project that has had no agent, whose id is its own", () => {
    const { groupId: _, ...unused } = saved(2, "willow");
    const willow = { id: unused.id, savedId: unused.id, name: "willow", agents: [] };
    const offered = choicesOf([willow], [unused]);
    expect([offered.length, choiceOf(offered, willow).name]).toEqual([2, "willow"]);
  });

  it("finds a live project, and a saved one with no agent in it", () => {
    const found = projects.slice(0, 2).map((project) => choiceOf(choices, project).name);
    expect(found).toEqual(["fern", "lark"]);
  });

  it("is Solo for no project, and for one that can't be started in", () => {
    const found = [undefined, ...projects.slice(2)].map((one) => choiceOf(choices, one).name);
    expect(found).toEqual(["Solo", "Solo", "Solo"]);
  });
});
