import { describe, expect, it } from "vitest";
import { aProject, noProject } from "../../shell/projects.fixture.ts";
import { wireId } from "../../subjects/subjects.fixture.ts";
import { checkProjectName, lettersProblem } from "./checks.ts";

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

  it("refuses one in the list in any case, and takes what No project is called", () => {
    const projects = [aProject("Lark", [1]), aProject("Fern"), noProject()];
    const checked = ["LARK", "fern", "No project"].map((typed) =>
      checkProjectName(typed, projects),
    );
    expect(checked).toEqual([
      { problem: "Lark is already in the list." },
      { problem: "Fern is already in the list." },
      { name: "No project" },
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
