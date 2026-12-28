// @vitest-environment happy-dom
import { act } from "react";
import { afterEach, describe, expect, it } from "vitest";
import { RenameAgent, type RenameAgentProps } from "./RenameAgent.tsx";
import { clear, draw, press } from "./page.fixture.ts";

afterEach(clear);

/** What the rename is given for lark-3, with `over` in place of its own. */
const renaming = (over: Partial<RenameAgentProps> = {}): Parameters<typeof RenameAgent>[0] => ({
  name: "lark-3",
  called: "@lark-3",
  harness: "claude-code",
  isRemote: false,
  onRename: () => Promise.resolve(null),
  pinned: undefined,
  onPin: () => undefined,
  ...over,
});

/** Types `name` in the rename's field and saves it, letting the answer land. */
async function rename(name: string) {
  press("Rename");
  const input = document.querySelector<HTMLInputElement>(".rename input");
  act(() => {
    // Through the prototype, past React's own tracking of the value, as typing sets it.
    if (input !== null) Reflect.set(HTMLInputElement.prototype, "value", name, input);
    input?.dispatchEvent(new Event("input", { bubbles: true }));
  });
  await act(async () => {
    input?.form?.dispatchEvent(new Event("submit", { bubbles: true, cancelable: true }));
    await Promise.resolve();
  });
}

const problem = () => document.querySelector(".rename [role=alert]")?.textContent;

describe("RenameAgent", () => {
  it.each([
    ["one over the longest", "x".repeat(41)],
    ["one shaped as an id", "agent_019a7b2c3d4e7f00a1b2c3d4e5f60718"],
    ["one with a space", "not a name"],
  ])("says the rule and asks nothing for a name no agent can have: %s", async (_, name) => {
    const asked: string[] = [];
    draw(
      RenameAgent,
      renaming({
        onRename: (wanted) => {
          asked.push(wanted);
          return Promise.resolve(null);
        },
      }),
    );
    await rename(name);
    expect([asked, problem()]).toEqual([[], expect.stringContaining("1 to 40")]);
  });

  it("drops one @ typed before the name, and no more", async () => {
    const asked: string[] = [];
    const said: unknown[] = [];
    for (const typed of ["@wren", "@@wren", "@"]) {
      draw(
        RenameAgent,
        renaming({
          onRename: (name) => {
            asked.push(name);
            return Promise.resolve(null);
          },
        }),
      );
      await rename(typed);
      said.push(problem());
      clear();
    }
    const rule = expect.stringContaining("1 to 40");
    expect([asked, said]).toEqual([["wren"], [undefined, rule, rule]]);
  });

  it("warns of the session's old name only for Claude Code", () => {
    const notes = (["claude-code", "codex"] as const).map((harness) => {
      const { box } = draw(RenameAgent, renaming({ harness }));
      act(() => box.querySelector("button")?.click());
      return box.querySelector(".rename-note")?.textContent;
    });
    expect(notes).toEqual([
      "Its Claude Code session keeps the old name until it next starts.",
      undefined,
    ]);
  });
});
