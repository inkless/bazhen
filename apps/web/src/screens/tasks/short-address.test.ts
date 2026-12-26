// @vitest-environment happy-dom
import { createElement } from "react";
import { afterEach, describe, expect, it } from "vitest";
import { wireId } from "../../subjects/subjects.fixture.ts";
import { mounted } from "../needs-you/needs.fixture.ts";
import { useShortAddress } from "./short-address.ts";
import { readTask } from "./tasks.fixture.ts";

const { mount, unmount } = mounted();
afterEach(unmount);

const ID = wireId("task", 1);
type Task = Parameters<typeof useShortAddress>[1];

const withShortId = (shortId: string | null): Task => ({
  status: "ready",
  stale: false,
  data: readTask({ card: { shortId } }),
});

/** Where the page is once the address names `task` by `id`, and whether it said it would move. */
function moved(id: string, task: Task, below?: Parameters<typeof useShortAddress>[2]) {
  window.history.replaceState(null, "", "/here");
  const said: boolean[] = [];
  const Address = () => {
    said.push(useShortAddress(id, task, below));
    return null;
  };
  mount().render(createElement(Address));
  unmount();
  return [said[0], window.location.pathname];
}

describe("useShortAddress", () => {
  it("turns an id that isn't the task's short one into it, on the task's page and its files'", () => {
    const task = withShortId("LK-214");
    expect([
      moved(ID, task),
      moved("lk-214", task),
      moved(ID, task, { path: "files/a b.md" }),
      moved(ID, task, { at: "files" }),
    ]).toEqual([
      [true, "/tasks/LK-214"],
      [true, "/tasks/LK-214"],
      [true, "/tasks/LK-214/files/files/a%20b.md"],
      [true, "/tasks/LK-214/files"],
    ]);
  });

  it("stays at the short id, at a task with none, and while the task isn't read", () => {
    const stays = [
      moved("LK-214", withShortId("LK-214")),
      moved(ID, withShortId(null), { path: "plan.md" }),
      moved(ID, { status: "loading" }),
    ];
    expect(stays).toEqual(stays.map(() => [false, "/here"]));
  });
});
