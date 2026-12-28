import { describe, expect, it } from "vitest";
import { z } from "zod";
import { AgentName } from "./agent-name.ts";

/** A well-formed id's body, after its prefix. */
const BODY = "019a7b2c3d4e7f00a1b2c3d4e5f60718";
const takes = (name: string) => AgentName.safeParse(name).success;
/** What a client in another language enforces: the generated schema's pattern, case and all. */
const schemaTakes = (name: string) => {
  const pattern = Reflect.get(z.toJSONSchema(AgentName), "pattern");
  return new RegExp(String(pattern)).test(name);
};

describe("AgentName", () => {
  it("takes letters, digits, - and _ up to 40, and nothing else", () => {
    expect([
      takes("ALPHA-127_a"),
      takes("x".repeat(40)),
      takes("x".repeat(41)),
      takes("a b"),
    ]).toEqual([true, true, false, false]);
  });

  it("starts with a letter or digit, so a command line never reads it as an option", () => {
    expect([takes("-x"), takes("--help"), takes("_x"), takes("7x")]).toEqual([
      false,
      false,
      false,
      true,
    ]);
  });

  it("is never a whole id of any kind, and may start as one does", () => {
    const kinds = ["host", "env", "agent", "task", "asgn", "attn", "ntc", "msg", "term", "dev"];
    const ids = [...kinds, "att", "lease"].map((p) => `${p}_${BODY}`);
    expect([ids.filter(takes), takes("agent_tools-1"), takes(`AGENT_${BODY}`)]).toEqual([
      [],
      true,
      true,
    ]);
  });

  it("holds every rule in the published schema too", () => {
    expect([
      schemaTakes("ALPHA-127"),
      schemaTakes("agent_tools"),
      schemaTakes(`task_${BODY}`),
      schemaTakes("-x"),
    ]).toEqual([true, true, false, false]);
  });
});
