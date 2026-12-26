import { describe, expect, it } from "vitest";
import { grouped } from "./verbs.ts";

const all = (...verbs: string[]) => verbs.map((verb) => ({ verb, readOnly: true }));

describe("the commands an agent runs unasked", () => {
  it("are grouped by what they are about, in the order they come", () => {
    const verbs = all("agents list", "tasks", "agents send", "inbox escalate", "terminals screen");
    expect(grouped(verbs)).toEqual([
      { about: "Agents", verbs: "list, send", reading: undefined },
      { about: "Tasks", verbs: "every command", reading: undefined },
      { about: "Questions to you", verbs: "ask one", reading: undefined },
      { about: "Terminals", verbs: "read a screen", reading: undefined },
    ]);
  });

  it("say which are left where an agent only reads, if not all are", () => {
    const verbs = [
      { verb: "tasks list", readOnly: true },
      { verb: "tasks start", readOnly: false },
      { verb: "inbox withdraw", readOnly: false },
    ];
    expect(grouped(verbs)).toEqual([
      { about: "Tasks", verbs: "list, start", reading: "list" },
      { about: "Questions to you", verbs: "take one back", reading: "" },
    ]);
  });

  it("are shown by their own words where another version of the daemon has more", () => {
    expect(grouped(all("notes write now"))).toEqual([
      { about: "notes", verbs: "write now", reading: undefined },
    ]);
  });
});
