import type { ListedTask, StateList } from "../../subjects/task-list.ts";
import type { BoardList } from "./choices.tsx";
import type { ReadLists } from "../../subjects/paged.ts";
import type { AvailableTaskRow, FinishedTaskRow, HeldTaskRow } from "@bazhen/protocol/web";

/** The tasks of a test or a story, by where they stand. */
export interface Stood {
  readonly held?: readonly HeldTaskRow[];
  readonly available?: readonly AvailableTaskRow[];
  readonly putOff?: readonly AvailableTaskRow[];
  readonly finished?: readonly FinishedTaskRow[];
}

/** `stood` as the daemon lists them. */
export const listedTasks = ({
  held = [],
  available = [],
  putOff = [],
  finished = [],
}: Stood): readonly ListedTask[] => [
  ...held.map((task) => ({ stands: "held" as const, task })),
  ...available.map((task) => ({ stands: "available" as const, task })),
  ...putOff.map((task) => ({ stands: "put_off" as const, task })),
  ...finished.map((task) => ({ stands: "finished" as const, task })),
];

const STANDS = { held: "held", available: "available", put_off: "putOff" } as const;

export const stateOf = (listed: ListedTask): StateList =>
  listed.stands === "finished" ? listed.task.outcome : STANDS[listed.stands];

/**
 * What `GET /v1/tasks` answers of `tasks`, in the order they are in: by list and project, and
 * `size` at a time. It knows no words and no times.
 */
export const answersTasks =
  (tasks: readonly ListedTask[], size = 100) =>
  (path: string) => {
    const { searchParams: query } = new URL(path, "http://bazhen");
    const [list, project, limit] = ["list", "project", "limit"].map((name) => query.get(name));
    const of = tasks.filter(
      (listed) =>
        (!list || stateOf(listed) === list) &&
        (project === null || project === undefined || (listed.task.project ?? "") === project),
    );
    const from = Number(query.get("after") ?? 0);
    const to = from + Math.min(size, Number(limit ?? size));
    return {
      tasks: of.slice(from, to),
      count: of.length,
      next: to < of.length ? String(to) : null,
    };
  };

/** The board's lists as `stood` gives them: those it opens with, or each state's where `isAll`. */
export function readLists(stood: Stood, isAll = false): ReadLists<BoardList, ListedTask> {
  const answer = answersTasks(listedTasks(stood));
  const read = (name: BoardList, query: string) => {
    const { tasks: rows, count, next } = answer(`/v1/tasks?${query}`);
    return [name, { rows, count, next, more: "idle" }] as const;
  };
  const whole = (list: StateList) => read(list, `list=${list}`);
  return {
    key: "",
    lists: new Map(
      isAll
        ? [whole("held"), whole("available"), whole("done"), whole("putOff"), whole("cancelled")]
        : [
            whole("held"),
            whole("available"),
            read("done", "list=done&limit=5"),
            read("every", "limit=1"),
          ],
    ),
  };
}
