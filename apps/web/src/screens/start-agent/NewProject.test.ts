import { describe, expect, it } from "vitest";
import { wireId } from "../../subjects/subjects.fixture.ts";
import { checkProjectName } from "./NewProject.tsx";
import type { ProjectChoice } from "./ProjectField.tsx";

const listed = (name: string, isOff: boolean): ProjectChoice => ({
  id: name,
  name,
  note: "",
  isOff,
  project: { id: name, name, agents: [] },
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

  it("refuses one in the list in any case, but for one that can't be chosen there", () => {
    const choices = [listed("Lark", false), listed("Wren", true)];
    expect(["LARK", "wren"].map((typed) => checkProjectName(typed, choices))).toEqual([
      { problem: "Lark is already in the list." },
      { name: "wren" },
    ]);
  });
});
