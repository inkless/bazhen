import { describe, expect, it } from "vitest";
import { type RoleBook, byPriority, definitionOf, roleOf } from "./roles.ts";
import { roleDefinition } from "./roles.fixture.ts";

const agent = (id: string, role?: string) => ({
  id,
  labels: role === undefined ? {} : { role },
});

const book = (...roles: ReturnType<typeof roleDefinition>[]): RoleBook =>
  new Map(roles.map((role) => [role.key, role]));

const order = (agents: ReturnType<typeof agent>[], roles: RoleBook) =>
  byPriority(agents, roles)
    .map(({ id }) => id)
    .join("");

describe("roleOf", () => {
  it("is the agent's role label, whatever else it is labelled with, and null without one", () => {
    expect(
      [{ role: "lead", task: "t-1" }, { task: "t-1" }].map((labels) => roleOf({ labels })),
    ).toEqual(["lead", null]);
  });
});

describe("byPriority", () => {
  it("puts a higher priority first and keeps equals as they come, one below 0 last", () => {
    const roles = book(
      roleDefinition("qa", { priority: -1 }),
      roleDefinition("dev"),
      roleDefinition("boss", { priority: 5 }),
    );
    const agents = [agent("a", "qa"), agent("b", "dev"), agent("c"), agent("d", "boss")];
    expect(order([...agents, agent("e", "dev"), agent("f", "boss")], roles)).toBe("dfbcea");
  });

  it("goes by the file and by no role's name, the one the lead had before included", () => {
    const names = ["worker", "reviewer", "lead", "coordinator"];
    const agents = [...names.map((name) => agent(name.charAt(0), name)), agent("-")];
    const unlisted = book(...names.map((name) => roleDefinition(name)));
    const workerFirst = book(roleDefinition("worker", { priority: 1 }));
    expect([
      order(agents, book()),
      order(agents, unlisted),
      order(agents.toReversed(), workerFirst),
    ]).toEqual(["wrlc-", "wrlc-", "w-clr"]);
  });
});

describe("definitionOf", () => {
  it("is none for an agent with no role, nor for one whose role is gone", () => {
    const roles = book(roleDefinition("dev"));
    expect(
      [agent("a", "dev"), agent("b"), agent("c", "gone")].map((a) => definitionOf(a, roles)?.key),
    ).toEqual(["dev", undefined, undefined]);
  });
});
