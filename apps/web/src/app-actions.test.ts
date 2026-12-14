import { describe, expect, it } from "vitest";
import { appKeys } from "./app-actions.ts";

describe("keys.toml's app keys", () => {
  it("keeps those of the app's actions and names each action the app hasn't", () => {
    const goto = { action: "goto", chords: ["mod+k"] };
    const next = { action: "agent.next", chords: [] };
    expect(
      appKeys([
        goto,
        { action: "gotoo", chords: ["mod+j"] },
        next,
        { action: "pr.open", chords: ["mod+p"] },
      ]),
    ).toEqual({
      keys: [goto, next],
      problems: [
        { key: "app.gotoo", problem: "there is no such action" },
        { key: 'app."pr.open"', problem: "there is no such action" },
      ],
    });
  });

  it("names nothing when every action is the app's", () => {
    expect(appKeys([{ action: "shortcuts", chords: ["mod+/"] }]).problems).toEqual([]);
  });
});
