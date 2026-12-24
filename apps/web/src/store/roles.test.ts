import { describe, expect, it } from "vitest";
import { LEAD, roleDefinition, rolesAnswer } from "./roles.fixture.ts";
import { fakeStores } from "./stores.fixture.ts";

const WORKER = roleDefinition("worker");
const settle = () => new Promise((resolve) => setTimeout(resolve, 0));

/** The page's roles, none read yet, each read answered by the next of `answers`: null refuses it. */
function open(...answers: unknown[]) {
  const answer = () => answers.shift() ?? Promise.reject(new Error("busy"));
  const { stores, reads } = fakeStores(answer, undefined, true, null);
  const seen: string[] = [];
  const said = () => {
    const now = stores.roles.current();
    return now.status === "ready" ? now.roles.map(({ key }) => key).join(" ") : now.status;
  };
  stores.roles.watch(() => seen.push(said()));
  return { roles: stores.roles, reads, seen };
}

describe("the page's roles", () => {
  it("are loading until read, and again once a failed read is tried again", async () => {
    const { roles, seen } = open(null, rolesAnswer([LEAD]));
    const first = roles.current().status;
    roles.read();
    await settle();
    roles.read();
    await settle();
    expect([first, ...seen]).toEqual(["loading", "failed", "loading", "lead"]);
  });

  it("stay as read while they are read again, and if that fails", async () => {
    const { roles, seen } = open(rolesAnswer([LEAD]), null);
    roles.read();
    await settle();
    roles.read();
    await settle();
    expect(seen).toEqual(["lead"]);
  });

  it("are read whole from a daemon that lists roles by less than this page, or by more", async () => {
    const { priority: _priority, icon: _icon, color: _color, ...older } = WORKER;
    const newer = { ...WORKER, priority: 5, icon: "rocket", color: "teal", badge: "new" };
    const { roles } = open({ roles: [older, newer], problems: [], notices: [] });
    roles.read();
    await settle();
    const { badge: _badge, ...known } = newer;
    expect(roles.current()).toEqual({ status: "ready", roles: [WORKER, known] });
  });

  it("wake nothing when read again unchanged, so no line is drawn again", async () => {
    const { roles, seen } = open(rolesAnswer([LEAD]), rolesAnswer([{ ...LEAD }]));
    roles.read();
    await settle();
    const before = roles.current();
    roles.read();
    await settle();
    expect([seen.length, roles.current() === before]).toEqual([1, true]);
  });

  it("are those of the newest read, whichever answers last", async () => {
    const slow = Promise.withResolvers<unknown>();
    const { roles, reads, seen } = open(slow.promise, rolesAnswer([LEAD, WORKER]));
    roles.read();
    await settle();
    roles.read();
    await settle();
    slow.resolve(rolesAnswer([WORKER]));
    await settle();
    expect([reads.map((read) => read?.signal?.aborted), seen]).toEqual([
      [true, false],
      ["lead worker"],
    ]);
  });
});
