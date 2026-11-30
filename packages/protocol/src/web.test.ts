import { describe, expect, it } from "vitest";
import * as generated from "./gen/constants.ts";
import { oscColour } from "./theme.ts";
import { AgentName, AgentRef } from "./web.ts";

describe("the web's protocol", () => {
  it("refuses a name with the rule a person can read, not the pattern", () => {
    for (const typed of ["-not-a-name", "a".repeat(41), "agent_0193d1e5f3a87c4e9b2d6f7a8c1e3b5d"]) {
      const refused = AgentName.safeParse(typed);
      expect(refused.error?.issues.map((i) => i.message)).toEqual([
        "a name is 1 to 40 letters, digits, - or _, starts with a letter or digit, and isn't an id",
      ]);
    }
  });

  it("draws a terminal in colours an OSC reply can spell, as the holder tells a program", () => {
    const drawn = Object.values(generated.TERMINAL_COLOURS).flatMap((c) => [c.text, c.background]);
    expect(drawn).toHaveLength(4);
    for (const colour of drawn) {
      expect(colour).toMatch(/^#[0-9a-f]{6}$/);
      expect(oscColour(colour)).toMatch(/^rgb:([0-9a-f]{4})\/([0-9a-f]{4})\/([0-9a-f]{4})$/);
    }
  });

  it("takes a name, and an id as a reference", () => {
    expect(AgentName.safeParse("agent_tools").success).toBe(true);
    expect(AgentRef.safeParse("agent_0193d1e5f3a87c4e9b2d6f7a8c1e3b5d").success).toBe(true);
  });
});
