// @vitest-environment happy-dom
import { act } from "react";
import { afterEach, describe, expect, it } from "vitest";
import { RenameAgent, type RenameAgentProps } from "./RenameAgent.tsx";
import { clear, draw, press } from "./page.fixture.ts";

afterEach(clear);

/** What the rename is given for lark-3, with `over` in place of its own. */
const renaming = (over: Partial<RenameAgentProps> = {}): RenameAgentProps => ({
  name: "lark-3",
  harness: "claude-code",
  onRename: () => Promise.resolve(null),
  ...over,
});

/** Types `name` in the rename's field and saves it, letting the answer land. */
async function rename(name: string) {
  press("Rename");
  const input = document.querySelector<HTMLInputElement>(".agent-rename input");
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

const problem = () => document.querySelector(".agent-rename [role=alert]")?.textContent;

describe("RenameAgent", () => {
  it("says beside the field why a name is refused, and keeps the field open", async () => {
    draw(RenameAgent, renaming({ onRename: () => Promise.resolve("lark-4 is taken.") }));
    await rename("lark-4");
    expect(problem()).toBe("lark-4 is taken.");
  });

  it("asks nothing for a name no agent can have", async () => {
    const asked: string[] = [];
    draw(
      RenameAgent,
      renaming({
        onRename: (name) => {
          asked.push(name);
          return Promise.resolve(null);
        },
      }),
    );
    await rename("not a name");
    expect([asked, typeof problem()]).toEqual([[], "string"]);
  });

  it("closes the field once renamed, giving focus back to Rename", async () => {
    draw(RenameAgent, renaming());
    await rename("lark-4");
    expect([document.querySelector(".agent-rename"), document.activeElement?.textContent]).toEqual([
      null,
      "Rename",
    ]);
  });
});
