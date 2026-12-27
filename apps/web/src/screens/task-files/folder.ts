import type { Route } from "../../shell/routes.ts";
import { type Folder, type FolderFile, placeOf } from "../../subjects/task-files.ts";

/** The page of a file of the notebook. */
export const fileRoute = (file: Pick<FolderFile, "address">): Route => ({
  name: "notebook-file",
  path: placeOf(file),
});

/** The page of the task or the agent whose folder it is. */
export const ownerRoute = ({ of, id }: Folder): Route =>
  of === "task" ? { name: "task", id } : { name: "agent", id };
