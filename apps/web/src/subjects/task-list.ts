import { type ListedTask, TaskList } from "@bazhen/protocol/web";
import type { ReadPage } from "./paged.ts";

export type { ListedTask };

/** A state's list, as the daemon is asked for it. */
export type StateList = "held" | "available" | "putOff" | "done" | "cancelled";

/** Which tasks are asked for: each left out for every one. */
export interface TasksAsked {
  readonly list?: StateList;
  /** A project's name, empty for the tasks in none. */
  readonly project?: string;
  readonly since?: string;
  readonly before?: string;
  readonly limit?: number;
}

export const listedId = ({ task }: ListedTask): string => task.id;

/** Reads the tasks that `asked` says as each page is read, as a time may be counted from now. */
export const tasksRead =
  (asked: () => TasksAsked): ReadPage<ListedTask> =>
  async (client, after, signal) => {
    const query = new URLSearchParams();
    for (const [name, value] of Object.entries({ ...asked(), after: after ?? undefined })) {
      if (value !== undefined) query.set(name, String(value));
    }
    const path = `/v1/tasks?${query.toString()}`;
    const { tasks, count, next } = await client.get(path, TaskList, { signal });
    return { rows: tasks, count, next };
  };
