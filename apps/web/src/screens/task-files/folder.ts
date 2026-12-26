import type { Route } from "../../shell/routes.ts";
import type { Folder } from "../../subjects/task-files.ts";

/** Where the file at `path` of the folder opens: on a page of its own, or in an agent's Details. */
export const fileRoute = ({ of, id }: Folder, path: string): Route =>
  of === "task" ? { name: "task-file", id, path } : { name: "agent", id, file: path };

/** The page of the task or the agent whose folder it is. */
export const ownerRoute = ({ of, id }: Folder): Route =>
  of === "task" ? { name: "task", id } : { name: "agent", id };
