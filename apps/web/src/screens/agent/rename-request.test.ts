// @vitest-environment happy-dom
import { act, createElement } from "react";
import { afterEach, describe, expect, it } from "vitest";
import { mounted } from "../needs-you/needs.fixture.ts";
import { wireId } from "./agent.fixture.ts";
import { useRenameAgent } from "./rename-request.ts";

const { mount, unmount } = mounted();
afterEach(unmount);

const refused = (code: string, message: string) =>
  Promise.reject(Object.assign(new Error(message), { problem: { code, message } }));

/** Renames agent "lark-3" to "wren", answered by `reply`: what came of it, and the toasts said. */
async function renamed(reply: () => unknown) {
  const page = mount(reply);
  const seen: ReturnType<typeof useRenameAgent>[] = [];
  const Probe = () => {
    seen.push(useRenameAgent());
    return null;
  };
  page.render(createElement(Probe));
  const outcome = await act(async () =>
    seen[0]?.(wireId("agent", 1), "lark-3", "wren").catch(() => "rejected"),
  );
  return [outcome, [...document.querySelectorAll(".toast")].map((e) => e.textContent)];
}

describe("useRenameAgent", () => {
  it("gives why a name is taken, for its field to say, and no toast", async () => {
    const outcome = await renamed(() => refused("conflict", "wren is another agent's name."));
    expect(outcome).toEqual([expect.stringContaining("wren is another agent's name."), []]);
  });

  it("says any other failure in a toast that names the agent, and rejects", async () => {
    const outcome = await renamed(() => refused("unavailable", "The store is shut."));
    expect(outcome).toEqual([
      "rejected",
      [expect.stringMatching(/Rename didn't go through for lark-3\..*The store is shut\./)],
    ]);
  });
});
