import { AgentListRow } from "@bazhen/protocol/web";
import { describe, expect, it } from "vitest";
import type { Project } from "../../shell/project.tsx";
import { projectsBody } from "../../shell/projects.fixture.ts";
import { wireId } from "../../subjects/subjects.fixture.ts";
import { checkProjectName, lettersProblem } from "./checks.ts";

const live = (name: string, agents: readonly number[]): Project => ({
  id: name,
  name,
  agents: AgentListRow.array().parse(projectsBody([[name, agents]]).lists["agents"]),
});

describe("checkProjectName", () => {
  it("takes a name trimmed, up to 60 characters however many units each is", () => {
    const names = [" Lark ", "𝕏".repeat(60)].map((typed) => checkProjectName(typed, []));
    expect(names).toEqual([{ name: "Lark" }, { name: "𝕏".repeat(60) }]);
  });

  it("refuses what the daemon would: nothing, too much, the invisible and an id", () => {
    const id = wireId("proj", 1).toUpperCase();
    const refused = [" ", "a".repeat(61), "a\u202eb", id].map((typed) =>
      checkProjectName(typed, []),
    );
    expect(refused).toEqual(refused.map(() => ({ problem: expect.stringMatching(/1 to 60/) })));
  });

  it("refuses one saved or with live agents in any case, and takes one whose agents have gone", () => {
    const projects = [
      live("Lark", [1]),
      { ...live("Fern", []), savedId: wireId("proj", 1) },
      live("Wren", []),
    ];
    expect(["LARK", "fern", "wren"].map((typed) => checkProjectName(typed, projects))).toEqual([
      { problem: "Lark is already in the list." },
      { problem: "Fern is already in the list." },
      { name: "wren" },
    ]);
  });
});

describe("lettersProblem", () => {
  it("takes 2 to 4 capitals and nothing else", () => {
    const taken = ["A", "AB", "ABCD", "ABCDE", "A1", "ÀB", "ab"].filter(
      (letters) => lettersProblem(letters) === null,
    );
    expect(taken).toEqual(["AB", "ABCD"]);
  });
});
