// @vitest-environment happy-dom
import { act, createElement } from "react";
import { afterEach, describe, expect, it } from "vitest";
import { mounted } from "../needs-you/needs.fixture.ts";
import { useSetNotes } from "./notes-request.ts";

const { mount, unmount } = mounted();
afterEach(unmount);

/** Sets the folder of agent "lark-3", refused with `code`: what came of it, and the toasts said. */
async function set(code: string, message: string) {
  const page = mount(() => null);
  const refuse = () =>
    Promise.reject(Object.assign(new Error(message), { problem: { code, message } }));
  const seen: ReturnType<typeof useSetNotes>[] = [];
  const Probe = () => {
    seen.push(useSetNotes("lark-3", refuse, () => undefined));
    return null;
  };
  page.render(createElement(Probe));
  const outcome = await act(async () => seen[0]?.("lurk/size").catch(() => "rejected"));
  return [outcome, [...document.querySelectorAll(".toast")].map((e) => e.textContent)];
}

describe("useSetNotes", () => {
  it.each(["lark/tasks holds the tasks' own folders", "It is a file."])(
    "gives why a folder can't be the agent's, as a sentence for its field, and no toast: %s",
    async (said) => {
      const outcome = await set("invalid_request", said);
      expect(outcome).toEqual([`${said.replace(/\.$/, "")}.`, []]);
    },
  );

  it("says any other failure in a toast that names the agent, and rejects", async () => {
    const outcome = await set("unavailable", "The store is shut.");
    expect(outcome).toEqual([
      "rejected",
      [expect.stringMatching(/didn't go through for lark-3\..*The store is shut\./)],
    ]);
  });
});
