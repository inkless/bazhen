// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import { useLastConversation } from "./conversations.ts";
import { fakeSubjects, wireId } from "./subjects.fixture.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
});

const past = (n: number, heldBy: string | null = null) => ({
  id: `0190a000-0000-7000-8000-00000000000${n}`,
  title: `Conversation ${n}`,
  updatedAt: "2026-12-20T10:00:00.000Z",
  heldBy,
});

/** Draws the last conversation of each folder it is given, over a client answering `reply`. */
function mount(reply: () => unknown) {
  const fake = fakeSubjects(reply);
  const root = createRoot(document.createElement("div"));
  roots.push(root);
  const seen: ReturnType<typeof useLastConversation>[] = [];
  const Probe = ({ cwd }: { cwd: string }) => {
    seen.push(useLastConversation("codex", cwd, 5));
    return null;
  };
  /** Draws each of `folders` in turn, then lets the last settle. */
  const draw = async (...folders: string[]) => {
    for (const cwd of folders) {
      act(() => root.render(createElement(fake.Provide, null, createElement(Probe, { cwd }))));
    }
    await act(() => new Promise((resolve) => setTimeout(resolve, 20)));
  };
  return { draw, seen, fake };
}

/** Asks for the last conversation of each of `folders` in turn, over a client answering `reply`. */
async function ask(reply: () => unknown, ...folders: string[]) {
  const { draw, seen, fake } = mount(reply);
  await draw(...folders);
  return { last: seen.at(-1), asked: fake.sent.flatMap((s) => (s.type === "get" ? s.path : [])) };
}

describe("useLastConversation", () => {
  it("gives the newest conversation no agent is on", async () => {
    const sessions = [past(3, wireId("agent", 1)), past(2), past(1)];
    const { last } = await ask(() => ({ sessions }), "~/lark");
    expect(last).toEqual(
      expect.objectContaining({
        status: "ready",
        last: expect.objectContaining({ title: "Conversation 2" }),
      }),
    );
  });

  it("gives none of another folder's conversations, however late they come", async () => {
    const late = Promise.withResolvers<unknown>();
    const replies = [late.promise, { sessions: [past(2)] }];
    const { draw, seen } = mount(() => replies.shift());
    await draw("~/lark");
    await draw("~/wren");
    await act(async () => late.resolve({ sessions: [past(1)] }));
    expect(seen.at(-1)).toEqual(
      expect.objectContaining({ last: expect.objectContaining({ title: "Conversation 2" }) }),
    );
  });

  it("stops the read of a folder left for another", async () => {
    const { draw, fake } = mount(() => new Promise(() => undefined));
    await draw("~/lark");
    await draw("~/wren");
    expect(fake.reads.map((read) => read?.signal?.aborted)).toEqual([true, false]);
  });

  it("asks for the folder typed last alone, once it has stood", async () => {
    const { asked } = await ask(() => ({ sessions: [] }), "", "~/l", "~/my lark");
    expect(asked).toEqual(["/v1/harnesses/codex/sessions?cwd=~%2Fmy%20lark"]);
  });

  it("says why a folder's conversations can't be read", async () => {
    const { last } = await ask(() => Promise.reject(new Error("no such folder")), "~/nowhere");
    expect(last).toEqual({ status: "failed", error: new Error("no such folder") });
  });
});
